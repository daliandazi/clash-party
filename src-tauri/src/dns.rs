//! DNS 设置（阶段 4b），行为对照 `src/main/core/dns.ts`，仅 macOS 生效。

use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tauri::{AppHandle, Runtime};
use tokio::process::Command;

const HELPER_SOCKET_PATH: &str = "/tmp/mihomo-party-helper.sock";

/// 定时器句柄：setPublicDNS / recoverDNS 离线时的 5 秒重试。
static SET_PUBLIC_DNS_TIMER: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);
static RECOVER_DNS_TIMER: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

fn abs_timeout(timeout: Option<Duration>) -> Duration {
    timeout.unwrap_or(Duration::from_secs(15))
}

/// `getDefaultDevice`：`route -n get default` 里的 `interface:` 行。
#[cfg(target_os = "macos")]
pub async fn get_default_device_macos() -> Result<String, String> {
    let out = Command::new("route")
        .args(["-n", "get", "default"])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    for line in text.lines() {
        if line.contains("interface:") {
            let device = line.trim().split(' ').skip(1).collect::<Vec<_>>().join(" ");
            if !device.is_empty() {
                return Ok(device);
            }
        }
    }
    Err("Get device failed".into())
}

/// 非 macOS 平台无默认设备（`dns.ts` 里 `getDefaultDevice` 不分平台，但消费方只在 macOS
/// 用到网络设备；这里保守地返回错误）。
#[cfg(not(target_os = "macos"))]
pub async fn get_default_device_macos() -> Result<String, String> {
    Err("Get device failed".into())
}

/// 对外统一入口（`getDefaultDevice`），与 TS 导出签名一致。
pub async fn get_default_device() -> Result<String, String> {
    get_default_device_macos().await
}

#[cfg(target_os = "macos")]
async fn get_default_service_macos() -> Result<String, String> {
    let device = get_default_device_macos().await?;
    let out = Command::new("networksetup")
        .args(["-listnetworkserviceorder"])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let order = String::from_utf8_lossy(&out.stdout).to_string();
    let block = order
        .split("\n\n")
        .find(|s| s.contains(&format!("Device: {device}")))
        .ok_or("Get networkservice failed")?;
    for line in block.lines() {
        if line.trim_start().starts_with('(') && line.contains(')') {
            // `(\d+) name` → 去掉 `(\d+) ` 前缀
            let rest = line.trim();
            if let Some(idx) = rest.find(')') {
                return Ok(rest[idx + 1..].trim().to_string());
            }
        }
    }
    Err("Get service failed".into())
}

#[cfg(target_os = "macos")]
async fn get_origin_dns_macos<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let service = get_default_service_macos().await?;
    let out = Command::new("networksetup")
        .args(["-getdnsservers", &service])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let dns = String::from_utf8_lossy(&out.stdout).to_string();
    if dns.starts_with("There aren't any DNS Servers set on") {
        crate::config::app::patch_app_config_impl(app, json!({ "originDNS": "Empty" })).await?;
    } else {
        let trimmed = dns.trim().replace('\n', " ");
        crate::config::app::patch_app_config_impl(app, json!({ "originDNS": trimmed })).await?;
    }
    Ok(())
}

/// 在 helper socket 上 POST `/dns`（最小 HTTP/1.1）。
#[cfg(target_os = "macos")]
async fn helper_set_dns(service: &str, dns: &str, timeout: Option<Duration>) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let body = json!({ "service": service, "dns": dns }).to_string();
    let timeout = abs_timeout(timeout);
    let fut = async {
        let mut stream = tokio::net::UnixStream::connect(HELPER_SOCKET_PATH)
            .await
            .map_err(|e| e.to_string())?;
        let request = format!(
            "POST /dns HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut response = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            response.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&response);
        let status_line = text.lines().next().unwrap_or("");
        if status_line.contains(" 200") || status_line.contains(" 2") {
            Ok(())
        } else {
            Err(format!("helper unexpected response: {status_line}"))
        }
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| "helper request timed out".to_string())?
}

#[cfg(target_os = "macos")]
async fn set_dns_macos(dns: &str, timeout: Option<Duration>) -> Result<(), String> {
    let service = get_default_service_macos().await?;
    match helper_set_dns(&service, dns, timeout).await {
        Ok(()) => Ok(()),
        Err(e) => {
            // 退出清理使用有界 helper 请求；此时不能弹授权框或启动无界 osascript fallback。
            if timeout.is_some() {
                return Err(e);
            }
            let shell = format!("networksetup -setdnsservers \"{service}\" {dns}");
            let command = format!("do shell script \"{shell}\" with administrator privileges");
            let out = Command::new("osascript")
                .args(["-e", &command])
                .output()
                .await
                .map_err(|e| e.to_string())?;
            if out.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            }
        }
    }
}

fn is_online() -> bool {
    crate::sysproxy::is_online()
}

/// `setPublicDNS` 的一次尝试：在线时执行；离线返回 Err 由上层调度重试。
#[cfg(target_os = "macos")]
async fn set_public_dns_attempt(app: &tauri::AppHandle) -> Result<(), String> {
    if !is_online() {
        return Err("offline".into());
    }
    let config = crate::config::app::get_app_config_value(app, false).await?;
    let origin_dns = config
        .get("originDNS")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if origin_dns.is_empty() {
        get_origin_dns_macos(app).await?;
        set_dns_macos("223.5.5.5", None).await?;
    }
    Ok(())
}

/// `setPublicDNS`：仅 macOS；离线时 5 秒后重试。
#[cfg(target_os = "macos")]
pub async fn set_public_dns(app: tauri::AppHandle) -> Result<(), String> {
    // 取消旧重试
    if let Some(h) = SET_PUBLIC_DNS_TIMER.lock().ok().and_then(|mut g| g.take()) {
        h.abort();
    }
    if set_public_dns_attempt(&app).await.is_ok() {
        return Ok(());
    }
    // 离线：5 秒后重试，直到成功（与 TS 的 setTimeout(setPublicDNS, 5000) 语义一致）
    let handle = tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if set_public_dns_attempt(&app).await.is_ok() {
                break;
            }
        }
    });
    if let Ok(mut g) = SET_PUBLIC_DNS_TIMER.lock() {
        *g = Some(handle);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub async fn set_public_dns(_app: tauri::AppHandle) -> Result<(), String> {
    Ok(())
}

/// `recoverDNS` 一次尝试：在线或 force 时执行；否则返回 Err 由上层调度重试。
#[cfg(target_os = "macos")]
async fn recover_dns_attempt(
    app: &tauri::AppHandle,
    timeout: Option<Duration>,
) -> Result<(), String> {
    if !is_online() {
        return Err("offline".into());
    }
    let config = crate::config::app::get_app_config_value(app, false).await?;
    let origin_dns = config
        .get("originDNS")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !origin_dns.is_empty() {
        set_dns_macos(origin_dns, timeout).await?;
        crate::config::app::patch_app_config_impl(app, json!({ "originDNS": null })).await?;
    }
    Ok(())
}

/// `recoverDNS(force, timeout)`：仅 macOS。
#[cfg(target_os = "macos")]
pub async fn recover_dns(
    app: tauri::AppHandle,
    force: bool,
    timeout: Option<Duration>,
) -> Result<(), String> {
    if force {
        if let Some(h) = SET_PUBLIC_DNS_TIMER.lock().ok().and_then(|mut g| g.take()) {
            h.abort();
        }
        // force：直接执行（即使离线），有 timeout 时不兜底（由 set_dns_macos 处理）
        let config = crate::config::app::get_app_config_value(&app, false).await?;
        let origin_dns = config
            .get("originDNS")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !origin_dns.is_empty() {
            set_dns_macos(origin_dns, timeout).await?;
            crate::config::app::patch_app_config_impl(&app, json!({ "originDNS": null })).await?;
        }
        return Ok(());
    }

    if let Some(h) = RECOVER_DNS_TIMER.lock().ok().and_then(|mut g| g.take()) {
        h.abort();
    }
    if recover_dns_attempt(&app, timeout).await.is_ok() {
        return Ok(());
    }
    // 离线且非 force：5 秒后重试，直到在线
    let handle = tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if recover_dns_attempt(&app, timeout).await.is_ok() {
                break;
            }
        }
    });
    if let Ok(mut g) = RECOVER_DNS_TIMER.lock() {
        *g = Some(handle);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub async fn recover_dns(
    _app: tauri::AppHandle,
    _force: bool,
    _timeout: Option<Duration>,
) -> Result<(), String> {
    Ok(())
}

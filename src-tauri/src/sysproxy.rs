//! 系统代理与 PAC（阶段 4a）。
//!
//! 行为对照 `src/main/sys/sysproxy.ts`。前端 channel `triggerSysProxy` 对应这里的
//! `trigger_sys_proxy_checked`（开启前先确认内核在 mixed-port 监听）；Node 内部
//! 调用（manager / init / entry 退出清理）经 rust-bridge 走 `trigger_sys_proxy`。

use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

use serde_json::json;

use crate::app_config::{self, AppConfig};

const HELPER_SOCKET_PATH: &str = "/tmp/mihomo-party-helper.sock";
#[cfg(target_os = "macos")]
const HELPER_PATH: &str = "/Library/PrivilegedHelperTools/party.mihomo.helper";
#[cfg(target_os = "macos")]
const HELPER_PLIST_PATH: &str = "/Library/LaunchDaemons/party.mihomo.helper.plist";
#[cfg(target_os = "macos")]
const HELPER_SERVICE: &str = "system/party.mihomo.helper";
/// helper 不可达（ECONNREFUSED / ENOENT）时错误信息的前缀，用于触发修复流程。
#[cfg(target_os = "macos")]
const HELPER_CONNECT_ERR: &str = "helper unreachable";

/// 与 `sysproxy.ts` 的 `defaultBypass` 一致。
pub fn default_bypass() -> Vec<String> {
    if cfg!(target_os = "linux") {
        return vec![
            "localhost".into(),
            "127.0.0.1".into(),
            "192.168.0.0/16".into(),
            "10.0.0.0/8".into(),
            "172.16.0.0/12".into(),
            "::1".into(),
        ];
    }
    if cfg!(target_os = "windows") {
        return vec![
            "localhost".into(),
            "127.*".into(),
            "192.168.*".into(),
            "10.*".into(),
            "172.16.*".into(),
            "172.17.*".into(),
            "172.18.*".into(),
            "172.19.*".into(),
            "172.20.*".into(),
            "172.21.*".into(),
            "172.22.*".into(),
            "172.23.*".into(),
            "172.24.*".into(),
            "172.25.*".into(),
            "172.26.*".into(),
            "172.27.*".into(),
            "172.28.*".into(),
            "172.29.*".into(),
            "172.30.*".into(),
            "172.31.*".into(),
            "<local>".into(),
        ];
    }
    // macOS
    vec![
        "127.0.0.1".into(),
        "192.168.0.0/16".into(),
        "10.0.0.0/8".into(),
        "172.16.0.0/12".into(),
        "localhost".into(),
        "*.local".into(),
        "*.crashlytics.com".into(),
        "<local>".into(),
    ]
}

/// 过滤空白项并拼接：Windows 用 `;`，其他平台用 `,`（与 `sysproxy.ts` 一致）。
pub fn format_bypass(bypass: &[String], is_windows: bool) -> String {
    let sep = if is_windows { ";" } else { "," };
    bypass
        .iter()
        .map(|e| e.trim())
        .filter(|e| !e.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

/// 在线判断：存在非回环且非 link-local 的网卡地址就算在线（与 shim `net.isOnline` 一致）。
pub fn is_online() -> bool {
    match if_addrs::get_if_addrs() {
        Ok(addrs) => addrs.into_iter().any(|i| {
            if i.is_loopback() {
                return false;
            }
            match i.ip() {
                std::net::IpAddr::V4(v4) => !v4.is_link_local(),
                std::net::IpAddr::V6(_) => true,
            }
        }),
        Err(_) => false,
    }
}

fn load_config(data_dir: &Path) -> (AppConfig, app_config::MihomoConfig) {
    let app_cfg = app_config::read_app_config(&crate::paths::app_config_path(data_dir));
    let mihomo_cfg = app_config::read_mihomo_config(&data_dir.join("mihomo.yaml"));
    (app_cfg, mihomo_cfg)
}

fn proxy_host(config: &AppConfig) -> String {
    config
        .sys_proxy
        .host
        .clone()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

// ---------------------------------------------------------------------------
// macOS helper：通过 /tmp/mihomo-party-helper.sock 上的最小 HTTP 调用提权 helper
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

#[cfg(target_os = "macos")]
fn is_socket_file_exists() -> bool {
    std::path::Path::new(HELPER_SOCKET_PATH).exists()
}

#[cfg(target_os = "macos")]
async fn is_helper_running() -> bool {
    let output = Command::new("pgrep")
        .args(["-f", "party.mihomo.helper"])
        .output()
        .await;
    match output {
        Ok(o) => !o.stdout.is_empty(),
        Err(_) => false,
    }
}

#[cfg(target_os = "macos")]
async fn is_helper_service_registered() -> bool {
    let output = Command::new("/bin/launchctl")
        .args(["print", HELPER_SERVICE])
        .output()
        .await;
    output.map(|o| o.status.success()).unwrap_or(false)
}

#[cfg(target_os = "macos")]
async fn start_helper_service(force_repair: bool) -> Result<(), String> {
    let source_helper = shell_quote(
        &crate::paths::resources_files_dir()
            .join("party.mihomo.helper")
            .to_string_lossy(),
    );
    let source_plist = shell_quote(
        &crate::paths::resources_files_dir()
            .join("party.mihomo.helper.plist")
            .to_string_lossy(),
    );
    let installed_helper = shell_quote(HELPER_PATH);
    let installed_plist = shell_quote(HELPER_PLIST_PATH);
    let socket = shell_quote(HELPER_SOCKET_PATH);

    let force = if force_repair { "true" } else { "false" };
    let shell = format!(
        "if {force} || [ ! -x {installed_helper} ] || [ ! -f {installed_plist} ] || ! /bin/launchctl print {HELPER_SERVICE} >/dev/null 2>&1; then \
         [ -f {source_helper} ] && [ -f {source_plist} ] || exit 1; \
         /bin/launchctl bootout {HELPER_SERVICE} >/dev/null 2>&1 || true; \
         /bin/mkdir -p /Library/PrivilegedHelperTools /Library/LaunchDaemons; \
         /bin/rm -f {socket}; \
         /usr/bin/install -o root -g wheel -m 544 {source_helper} {installed_helper}; \
         /usr/bin/install -o root -g wheel -m 644 {source_plist} {installed_plist}; \
         /bin/launchctl enable {HELPER_SERVICE} >/dev/null 2>&1 || true; \
         /bin/launchctl bootstrap system {installed_plist}; \
         else /bin/launchctl kickstart -k {HELPER_SERVICE}; fi"
    );
    let command = format!(
        "do shell script {} with administrator privileges",
        json!(shell)
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &command])
        .output()
        .await
        .map_err(|e| format!("osascript: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "osascript start helper failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    Ok(())
}

#[cfg(target_os = "macos")]
async fn request_socket_recreation() -> Result<(), String> {
    let shell = "pkill -USR1 -f party.mihomo.helper";
    let command = format!(
        "do shell script {} with administrator privileges",
        json!(shell)
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &command])
        .output()
        .await
        .map_err(|e| format!("osascript: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "osascript signal helper failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    tokio::time::sleep(Duration::from_millis(1000)).await;
    Ok(())
}

/// 在 helper Unix socket 上发一个最小 HTTP/1.1 请求。
#[cfg(target_os = "macos")]
async fn helper_http(
    method: &str,
    path: &str,
    body: &str,
    timeout: Option<Duration>,
) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let timeout = timeout.unwrap_or(Duration::from_secs(15));
    let fut = async {
        let mut stream = tokio::net::UnixStream::connect(HELPER_SOCKET_PATH)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound => {
                    format!("{HELPER_CONNECT_ERR}: {e}")
                }
                _ => format!("helper connect: {e}"),
            })?;
        let body_bytes = body.as_bytes();
        let request = if body_bytes.is_empty() {
            format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        } else {
            format!(
                "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_bytes.len(),
                body
            )
        };
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|e| format!("helper write: {e}"))?;

        let mut response = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|e| format!("helper read: {e}"))?;
            if n == 0 {
                break;
            }
            response.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&response);
        let status_line = text.lines().next().unwrap_or("");
        if status_line.contains(" 200 ") || status_line.contains(" 2") {
            Ok(())
        } else {
            Err(format!("helper unexpected response: {status_line}"))
        }
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| "helper request timed out".to_string())?
}

/// `helperRequest` 的重试/修复逻辑，按 `sysproxy.ts` 原样移植。
#[cfg(target_os = "macos")]
async fn helper_request(
    method: &str,
    path: &str,
    body: &str,
    timeout: Option<Duration>,
    max_retries: usize,
) -> Result<(), String> {
    let mut last_error: Option<String> = None;

    for attempt in 0..=max_retries {
        match helper_http(method, path, body, timeout).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_error = Some(e.clone());
                if attempt < max_retries {
                    // 与 TS 一致：只有连接被拒/socket 不存在才尝试修复 helper
                    let is_conn_refused = e.starts_with(HELPER_CONNECT_ERR);
                    if is_conn_refused {
                        let running = is_helper_running().await;
                        let registered = is_helper_service_registered().await;
                        let socket_exists = is_socket_file_exists();
                        let plist_exists = std::path::Path::new(HELPER_PLIST_PATH).exists();

                        log::info!(
                            "Helper request failed (attempt {}/{}), checking helper status...",
                            attempt + 1,
                            max_retries + 1
                        );

                        if !running || !registered || !plist_exists {
                            log::info!("Helper service unavailable, repairing...");
                            match start_helper_service(!running).await {
                                Ok(()) => continue,
                                Err(se) => log::warn!("Failed to start helper service: {se}"),
                            }
                        } else if !socket_exists {
                            log::info!(
                                "Socket file missing but helper running, requesting recreation..."
                            );
                            match request_socket_recreation().await {
                                Ok(()) => continue,
                                Err(se) => log::warn!("Failed to request socket recreation: {se}"),
                            }
                        } else {
                            log::info!("Helper socket is unresponsive, restarting service...");
                            match start_helper_service(false).await {
                                Ok(()) => continue,
                                Err(se) => log::warn!("Failed to restart helper service: {se}"),
                            }
                        }
                    }
                }
                if attempt == max_retries {
                    return Err(last_error.unwrap_or(e));
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| "helper request failed".into()))
}

// ---------------------------------------------------------------------------
// 启用/禁用
// ---------------------------------------------------------------------------

async fn enable_sys_proxy(data_dir: &Path, helper_timeout: Option<Duration>) -> Result<(), String> {
    crate::pac::start(data_dir).await?;
    let (config, mihomo) = load_config(data_dir);
    let proxy_host = proxy_host(&config);
    let port = mihomo.mixed_port();
    let bypass = config
        .sys_proxy
        .bypass
        .clone()
        .unwrap_or_else(default_bypass);
    let formatted_bypass = format_bypass(&bypass, cfg!(target_os = "windows"));
    let mode = config.sys_proxy_mode();

    #[cfg(target_os = "macos")]
    {
        if mode == "auto" {
            let pac_url = format!(
                "http://{proxy_host}:{}/pac",
                crate::pac::port().unwrap_or(0)
            );
            let body = json!({ "url": pac_url }).to_string();
            helper_request("POST", "/pac", &body, helper_timeout, 2).await
        } else {
            let body = json!({
                "host": proxy_host,
                "port": port.to_string(),
                "bypass": formatted_bypass,
            })
            .to_string();
            helper_request("POST", "/global", &body, helper_timeout, 2).await
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = helper_timeout;
        if mode == "auto" {
            let url = format!(
                "http://{proxy_host}:{}/pac",
                crate::pac::port().unwrap_or(0)
            );
            set_auto_proxy(true, url).await
        } else {
            set_manual_proxy(true, proxy_host, port, formatted_bypass).await
        }
    }
}

async fn disable_sys_proxy(helper_timeout: Option<Duration>) -> Result<(), String> {
    crate::pac::stop();

    #[cfg(target_os = "macos")]
    {
        let retries = if helper_timeout.is_some() { 0 } else { 2 };
        helper_request("GET", "/off", "", helper_timeout, retries).await
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = helper_timeout;
        set_auto_proxy(false, String::new()).await?;
        set_manual_proxy(false, String::new(), 0, String::new()).await
    }
}

// ---------------------------------------------------------------------------
// Windows / Linux：sysproxy crate + 原生 PAC 设置
// ---------------------------------------------------------------------------

#[cfg(not(target_os = "macos"))]
async fn set_manual_proxy(
    enable: bool,
    host: String,
    port: u16,
    bypass: String,
) -> Result<(), String> {
    // sysproxy crate 是同步的（Windows 调 WinINet，Linux 起 gsettings 进程）
    tokio::task::spawn_blocking(move || {
        sysproxy::Sysproxy {
            enable,
            host,
            port,
            bypass,
        }
        .set_system_proxy()
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// PAC（auto）模式：`sysproxy` crate 不支持 autoproxy，这里复刻 `sysproxy-rs` 的
/// `triggerAutoProxy` 行为（Windows 写注册表 `AutoConfigURL`，Linux 用 gsettings）。
#[cfg(target_os = "windows")]
async fn set_auto_proxy(enable: bool, url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || set_auto_proxy_blocking(enable, &url))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(target_os = "windows")]
fn set_auto_proxy_blocking(enable: bool, url: &str) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            winreg::enums::KEY_SET_VALUE,
        )
        .map_err(|e| e.to_string())?;
    if enable {
        key.set_value("AutoConfigURL", &url.to_string())
            .map_err(|e| e.to_string())?;
    } else {
        let _ = key.delete_value("AutoConfigURL");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn set_auto_proxy(enable: bool, url: String) -> Result<(), String> {
    // gsettings：auto 模式 + autoconfig-url；关闭时恢复 none
    let mode = if enable { "'auto'" } else { "'none'" };
    let out = Command::new("gsettings")
        .args(["set", "org.gnome.system.proxy", "mode", mode])
        .status()
        .await
        .map_err(|e| e.to_string())?;
    if !out.success() {
        return Err("gsettings set mode failed".to_string());
    }
    if enable {
        let out = Command::new("gsettings")
            .args([
                "set",
                "org.gnome.system.proxy",
                "autoconfig-url",
                &format!("'{url}'"),
            ])
            .status()
            .await
            .map_err(|e| e.to_string())?;
        if !out.success() {
            return Err("gsettings set autoconfig-url failed".to_string());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 串行队列 + 序号重试（与 `triggerSysProxy` 的队列语义一致）
// ---------------------------------------------------------------------------

static QUEUE_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 串行队列：同一时刻只有一次系统代理操作在改系统状态。
/// 用 `Semaphore` 许可当守卫（`OwnedSemaphorePermit` 是 `Send`），跨 await 持许可时 future 仍可 Send。
static QUEUE: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::OnceLock::new();

fn queue() -> &'static std::sync::Arc<tokio::sync::Semaphore> {
    QUEUE.get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)))
}

/// 触发系统代理（对应 `triggerSysProxy(enable, { force?, helperTimeout? })`）。
///
/// `only_if_online_or_force`：离线且非 force 时 5 秒后重试，后来的调用会取消之前排队的
/// 重试（序号判断，与 TS 一致）。
async fn run_proxy_work(
    data_dir: &Path,
    enable: bool,
    helper_timeout: Option<Duration>,
) -> Result<(), String> {
    if enable {
        disable_sys_proxy(helper_timeout).await?;
        enable_sys_proxy(data_dir, helper_timeout).await?;
    } else {
        disable_sys_proxy(helper_timeout).await?;
    }
    Ok(())
}

pub async fn trigger_sys_proxy(
    data_dir: std::path::PathBuf,
    enable: bool,
    force: bool,
    helper_timeout: Option<Duration>,
) -> Result<(), String> {
    // 序列号单调递增；并行使最后一个调用生效（取消更早排队的重试）。
    let sequence = QUEUE_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;

    let guard = queue()
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;

    if is_online() || force {
        run_proxy_work(&data_dir, enable, helper_timeout).await?;
        drop(guard);
        return Ok(());
    }

    // 离线且非 force：释放串行锁，5 秒后重试（若期间有更新调用，序号判断会取消本次）。
    drop(guard);
    let data_dir_for_retry = data_dir;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if sequence != QUEUE_SEQUENCE.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let guard = match queue().clone().acquire_owned().await {
            Ok(g) => g,
            Err(e) => {
                log::error!("Failed to acquire sysproxy queue on retry: {e}");
                return;
            }
        };
        if let Err(e) = run_proxy_work(&data_dir_for_retry, enable, helper_timeout).await {
            log::error!("Failed to retry system proxy: {e}");
        }
        drop(guard);
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri 命令：前端 `triggerSysProxy` channel（triggerSysProxyChecked）
// ---------------------------------------------------------------------------

/// 开启前确认内核确实在 mixed-port 上监听，否则返回 i18n 错误文本。
#[tauri::command]
pub async fn trigger_sys_proxy_checked<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    enable: bool,
) -> Result<(), String> {
    let data_dir = crate::paths::data_dir(&app)?;

    if enable {
        let expected_port = {
            let mihomo = app_config::read_mihomo_config(&data_dir.join("mihomo.yaml"));
            mihomo.mixed_port()
        };

        // 调 node 的 getRuntimeConfig（mihomoRuntimeConfig handler），比较 mixed-port，
        // 重试 2 次，间隔 300ms、600ms（与 ensureMixedPortListening 的 bindMixedPort 一致）。
        let mut actual_port: Option<u16> = None;
        let mut last_query_error: Option<String> = None;
        let retry_delays = [Duration::from_millis(300), Duration::from_millis(600)];
        for (i, delay) in std::iter::once(Duration::ZERO)
            .chain(retry_delays.iter().copied())
            .enumerate()
        {
            if i > 0 {
                tokio::time::sleep(delay).await;
            }
            match get_runtime_mixed_port().await {
                Ok(Some(p)) => {
                    actual_port = Some(p);
                    if p == expected_port {
                        break;
                    }
                }
                Ok(None) => {}
                Err(e) => last_query_error = Some(e),
            }
            if actual_port == Some(expected_port) {
                break;
            }
        }

        let Some(actual_port) = actual_port else {
            log::warn!(
                "Failed to query core runtime config: {:?}",
                last_query_error
            );
            let lang = app_config::read_app_config(&crate::paths::app_config_path(&data_dir))
                .language()
                .to_string();
            return Err(crate::i18n::t(&lang, "mihomo.error.coreNotRunning"));
        };
        if actual_port != expected_port {
            let lang = app_config::read_app_config(&crate::paths::app_config_path(&data_dir))
                .language()
                .to_string();
            let msg = crate::i18n::t(&lang, "mihomo.error.mixedPortUnavailable")
                .replace("{{port}}", &expected_port.to_string());
            return Err(msg);
        }
    }

    trigger_sys_proxy(data_dir, enable, false, None).await
}

/// 通过 node_client 调 `mihomoRuntimeConfig`（返回内核 `/configs`），取 `mixed-port`。
async fn get_runtime_mixed_port() -> Result<Option<u16>, String> {
    let value = crate::node_client::invoke("mihomoRuntimeConfig", json!([])).await?;
    Ok(value
        .get("mixed-port")
        .and_then(|v| v.as_u64())
        .map(|v| v as u16))
}

/// 退出清理：force 关闭系统代理（helper 超时 750ms）。
pub async fn cleanup_on_exit(data_dir: std::path::PathBuf) {
    let started = std::time::Instant::now();
    let result = trigger_sys_proxy(data_dir, false, true, Some(Duration::from_millis(750))).await;
    log::info!(
        "exit cleanup: disable system proxy -> {result:?} in {:?}",
        started.elapsed()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bypass_with_platform_separator() {
        let entries = vec![
            "localhost".into(),
            "127.0.0.1".into(),
            "  ".into(),
            "192.168.0.0/16".into(),
        ];
        assert_eq!(
            format_bypass(&entries, false),
            "localhost,127.0.0.1,192.168.0.0/16"
        );
        assert_eq!(
            format_bypass(&entries, true),
            "localhost;127.0.0.1;192.168.0.0/16"
        );
    }

    #[test]
    fn default_bypass_matches_reference() {
        // macOS 非空白首项 127.0.0.1，Windows 含 <local>，Linux 含 ::1
        // 平台相关断言在运行时根据编译目标校验
        #[cfg(target_os = "macos")]
        {
            let b = default_bypass();
            assert_eq!(b[0], "127.0.0.1");
            assert!(b.contains(&"*.local".to_string()));
        }
        #[cfg(target_os = "windows")]
        {
            let b = default_bypass();
            assert_eq!(b[0], "localhost");
            assert!(b.contains(&"<local>".to_string()));
        }
        #[cfg(target_os = "linux")]
        {
            let b = default_bypass();
            assert_eq!(b[0], "localhost");
            assert!(b.contains(&"::1".to_string()));
        }
    }
}

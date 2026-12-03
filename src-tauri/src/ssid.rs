//! SSID 监听与切换（阶段 4b），行为对照 `src/main/sys/ssid.ts`。
//!
//! 切换逻辑（`handleSSIDChange`）与 TS 一致；写操作走已迁到 Rust 的 config 层
//! （`patchAppConfig`/`patchControledMihomoConfig`/`changeCurrentProfile`）。macOS 用
//! scutil 监听网络变化（退出后防抖 500ms，重启间隔 ≥1s），其他平台 15 秒轮询。

use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tauri::{AppHandle, Runtime};
use tokio::process::Command;

struct SsidState {
    last_ssid: Option<String>,
    profile_before_switch: Option<String>,
}

impl SsidState {
    fn new() -> Self {
        SsidState {
            last_ssid: None,
            profile_before_switch: None,
        }
    }
}

static STATE: std::sync::LazyLock<Mutex<SsidState>> =
    std::sync::LazyLock::new(|| Mutex::new(SsidState::new()));

/// 监听任务代数：stop 时递增，旧的监听循环据此退出。
static RUN_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn generation() -> u64 {
    RUN_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

// ---------------------------------------------------------------------------
// SSID 获取（纯解析逻辑 + 平台命令）
// ---------------------------------------------------------------------------

/// `airport -I` 输出解析（警告则视为失败）。
fn parse_airport_ssid(stdout: &str) -> Option<String> {
    if stdout.trim().starts_with("WARNING") {
        return None;
    }
    stdout.lines().find_map(|line| {
        let t = line.trim();
        if t.starts_with("SSID") {
            t.split(": ").nth(1).map(|s| s.trim().to_string())
        } else {
            None
        }
    })
}

/// `networksetup -listpreferredwirelessnetworks` 输出解析：取第二行。
fn parse_networksetup_ssid(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    if trimmed.starts_with("Preferred networks on") {
        let mut lines = trimmed.split('\n');
        lines.next();
        lines.next().map(|s| s.trim().to_string())
    } else {
        None
    }
}

/// `netsh wlan show interfaces` 输出解析。
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn parse_netsh_ssid(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let t = line.trim();
        if t.starts_with("SSID") {
            t.split(": ").nth(1).map(|s| s.trim().to_string())
        } else {
            None
        }
    })
}

/// `iwconfig | grep ESSID | awk -F'"' '{print $2}'` 输出解析。
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_iwconfig_ssid(stdout: &str) -> Option<String> {
    // 该 grep/awk 已经提取出 `"ssid"` 双引号内的内容；这里再剥离可能的残余引号。
    let t = stdout.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.trim_matches('"').to_string())
    }
}

#[cfg(target_os = "windows")]
async fn get_ssid_by_netsh() -> Result<String, String> {
    let out = Command::new("netsh")
        .args(["wlan", "show", "interfaces"])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    parse_netsh_ssid(&stdout).ok_or_else(|| "SSID not found".into())
}

#[cfg(target_os = "macos")]
async fn get_ssid_by_airport() -> Result<String, String> {
    let out = Command::new(
        "/System/Library/PrivateFrameworks/Apple80211.framework/Versions/Current/Resources/airport",
    )
    .arg("-I")
    .output()
    .await
    .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    parse_airport_ssid(&stdout).ok_or_else(|| "airport cannot be used".into())
}

#[cfg(target_os = "macos")]
async fn get_ssid_by_networksetup() -> Result<String, String> {
    if !crate::sysproxy::is_online() {
        return Err("offline".into());
    }
    let service = crate::dns::get_default_device().await?;
    let out = Command::new("networksetup")
        .args(["-listpreferredwirelessnetworks", &service])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    parse_networksetup_ssid(&stdout).ok_or_else(|| "SSID not found".into())
}

#[cfg(target_os = "linux")]
async fn get_ssid_by_iwconfig() -> Result<String, String> {
    let out = Command::new("sh")
        .args([
            "-c",
            "iwconfig 2>/dev/null | grep 'ESSID' | awk -F'\"' '{print $2}'",
        ])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    parse_iwconfig_ssid(&stdout).ok_or_else(|| "SSID not found".into())
}

#[allow(clippy::needless_return)]
pub async fn get_current_ssid() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        return get_ssid_by_netsh().await.ok();
    }
    #[cfg(target_os = "linux")]
    {
        return get_ssid_by_iwconfig().await.ok();
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(s) = get_ssid_by_airport().await {
            return Some(s);
        }
        return get_ssid_by_networksetup().await.ok();
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

// ---------------------------------------------------------------------------
// 切换逻辑
// ---------------------------------------------------------------------------

async fn handle_ssid_change<R: Runtime>(app: &AppHandle<R>) {
    let result = async {
        let config = crate::config::app::get_app_config_value(app, false).await?;
        let pause_ssid: Vec<String> = config
            .get("pauseSSID")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let ssid_profile_map: Vec<(String, String)> = config
            .get("ssidProfileMap")
            .and_then(|v| v.as_object())
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();

        if pause_ssid.is_empty() && ssid_profile_map.is_empty() {
            return Ok::<(), String>(());
        }

        let current_ssid = get_current_ssid().await;
        let (last_ssid, previous_ssid) = {
            let mut g = match STATE.lock() {
                Ok(g) => g,
                Err(_) => return Ok(()),
            };
            let last = g.last_ssid.clone();
            let previous = last.clone();
            g.last_ssid = current_ssid.clone();
            (last, previous)
        };
        if current_ssid == last_ssid {
            return Ok(());
        }

        let disable_dns_on_pause = config
            .get("disableDnsOnPauseSSID")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let control_dns = config.get("controlDns").and_then(|v| v.as_bool());
        let ssid_profile_restore = config
            .get("ssidProfileRestore")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        // 暂停 SSID → direct
        if let Some(current_ssid) = &current_ssid
            && pause_ssid.contains(current_ssid)
        {
            // 事件顺序与 TS 一致：先 controledMihomoConfigUpdated，再 appConfigUpdated。
            // patch_controled 会自动广播 controledMihomoConfigUpdated；app 事件按需随后发。
            crate::config::mihomo::patch_controled_mihomo_config_impl(
                app,
                json!({ "mode": "direct" }),
            )
            .await?;
            if disable_dns_on_pause {
                // patch_app_config_impl 会自动广播 appConfigUpdated（对照 TS 显式 send）。
                crate::config::app::patch_app_config_impl(
                    app,
                    json!({ "controlDnsBeforePause": control_dns, "controlDns": false }),
                )
                .await?;
            } else {
                crate::events::notify(app, "appConfigUpdated");
            }
            crate::tray::rebuild_tray_menu(app);
            crate::tray::refresh_tray_icon(app);
            return Ok(());
        }

        // 离开暂停 SSID → rule
        if let Some(previous) = &previous_ssid
            && pause_ssid.contains(previous)
            && current_ssid
                .as_ref()
                .map(|c| !pause_ssid.contains(c))
                .unwrap_or(true)
        {
            crate::config::mihomo::patch_controled_mihomo_config_impl(
                app,
                json!({ "mode": "rule" }),
            )
            .await?;
            crate::events::notify(app, "appConfigUpdated");
            crate::tray::rebuild_tray_menu(app);
            crate::tray::refresh_tray_icon(app);
        }

        // 映射 profile 切换
        if let Some(current_ssid) = &current_ssid
            && let Some(target) = ssid_profile_map
                .iter()
                .find(|(k, _)| k == current_ssid)
                .map(|(_, v)| v.clone())
        {
            if let Err(e) = switch_profile_for_ssid(app, &target, current_ssid).await {
                log::warn!("Failed to switch to profile {target} for SSID {current_ssid}: {e}");
            }
            return Ok(());
        }

        // 恢复之前的 profile
        if ssid_profile_restore {
            let before = {
                STATE
                    .lock()
                    .ok()
                    .and_then(|g| g.profile_before_switch.clone())
            };
            if let Some(before) = before {
                let current = crate::config::profile::get_profile_config_impl(app, false)
                    .await?
                    .get("current")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(current) = current
                    && current != before
                {
                    crate::config::profile::change_current_profile_impl(app, before.clone())
                        .await?;
                    crate::events::notify(app, "profileConfigUpdated");
                }
            }
            if let Ok(mut g) = STATE.lock() {
                g.profile_before_switch = None;
            }
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = result {
        log::debug!("SSID change handling failed: {e}");
    }
}

async fn switch_profile_for_ssid<R: Runtime>(
    app: &AppHandle<R>,
    target: &str,
    current_ssid: &str,
) -> Result<(), String> {
    if target.is_empty() {
        return Ok(());
    }
    let profile = crate::config::profile::get_profile_config_impl(app, false).await?;
    let current = profile
        .get("current")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if current.as_deref() == Some(target) {
        return Ok(());
    }
    let items = profile.get("items").and_then(|v| v.as_array());
    let exists = items
        .map(|arr| {
            arr.iter()
                .any(|i| i.get("id").and_then(|v| v.as_str()) == Some(target))
        })
        .unwrap_or(false);
    if !exists {
        log::warn!("SSID profile map references missing profile {target}");
        return Ok(());
    }

    {
        let mut g = STATE.lock().map_err(|e| e.to_string())?;
        if g.profile_before_switch.is_none() {
            g.profile_before_switch = current.clone();
        }
    }
    crate::config::profile::change_current_profile_impl(app, target.to_string()).await?;
    crate::events::notify(app, "profileConfigUpdated");
    log::info!("Auto-switched to profile {target} for SSID {current_ssid}");
    Ok(())
}

// ---------------------------------------------------------------------------
// 监听
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
async fn run_darwin_watcher<R: Runtime>(app: AppHandle<R>, gen_id: u64) {
    let mut last_restart: Option<std::time::Instant> = None;
    let min_restart = Duration::from_millis(1000);

    loop {
        if generation() != gen_id {
            return;
        }
        let now = std::time::Instant::now();
        if let Some(last) = last_restart
            && now.duration_since(last) < min_restart
        {
            tokio::time::sleep(min_restart - now.duration_since(last)).await;
        }
        last_restart = Some(std::time::Instant::now());

        // spawn scutil -w State:/Network/Global/IPv4
        let mut child = match Command::new("scutil")
            .args(["-w", "State:/Network/Global/IPv4"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                log::warn!("scutil watcher error, falling back to polling: {e}");
                run_poll_loop(app.clone(), gen_id).await;
                return;
            }
        };

        // 等 scutil 退出（网络变化），然后防抖 500ms 再检测，再重启监听
        let _ = child.wait().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        handle_ssid_change(&app).await;
    }
}

async fn run_poll_loop<R: Runtime>(app: AppHandle<R>, gen_id: u64) {
    // 与 TS 的 setInterval(handleSSIDChange, 15000) 一致：先睡 15 秒再检测（startSSIDCheck
    // 已经立即检测过一次），避免启动时重复执行一次冗余的 airport/netsh/iwconfig。
    loop {
        tokio::time::sleep(Duration::from_secs(15)).await;
        if generation() != gen_id {
            return;
        }
        handle_ssid_change(&app).await;
    }
}

/// `startSSIDCheck`：先立即检测一次，再启动监听。
pub async fn start_ssid_check<R: Runtime>(app: AppHandle<R>) {
    stop_ssid_check();
    handle_ssid_change(&app).await;

    let gen_id = RUN_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn(run_darwin_watcher(app, gen_id));
    }
    #[cfg(not(target_os = "macos"))]
    {
        tauri::async_runtime::spawn(run_poll_loop(app, gen_id));
    }
}

/// `stopSSIDCheck`：递增代数使旧的监听循环退出。
pub fn stop_ssid_check() {
    RUN_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_airport_ssid() {
        assert_eq!(
            parse_airport_ssid("            SSID: my-wifi\n  other"),
            Some("my-wifi".to_string())
        );
        assert_eq!(parse_airport_ssid("WARNING: airport"), None);
        assert_eq!(parse_airport_ssid("no ssid here"), None);
    }

    #[test]
    fn parses_networksetup_ssid() {
        assert_eq!(
            parse_networksetup_ssid("Preferred networks on en0:\n  my-wifi\n"),
            Some("my-wifi".to_string())
        );
        assert_eq!(parse_networksetup_ssid("nothing"), None);
    }

    #[test]
    fn parses_netsh_ssid() {
        assert_eq!(
            parse_netsh_ssid("    SSID                   : my-wifi\n"),
            Some("my-wifi".to_string())
        );
        assert_eq!(parse_netsh_ssid("no ssid"), None);
    }

    #[test]
    fn parses_iwconfig_ssid() {
        assert_eq!(
            parse_iwconfig_ssid("\"my-wifi\"\n"),
            Some("my-wifi".to_string())
        );
        assert_eq!(parse_iwconfig_ssid("   \n"), None);
    }
}

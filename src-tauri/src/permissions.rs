//! TUN 权限（阶段 4b），行为对照 `src/main/core/permissions.ts`。
//!
//! - `check_mihomo_core_permissions`：macOS/Linux 检查内核 setuid+root，Windows 检查管理员。
//! - `restart_as_admin`：Windows 用 PowerShell 提权重启，重启前经 Rust core manager 停内核。

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::DialogExt;
use tokio::process::Command;

#[cfg(target_os = "windows")]
use serde_json::Value;
#[cfg(target_os = "windows")]
use std::sync::{Mutex, OnceLock};

use crate::paths;

/// 内核名称白名单，与 `permissions.ts` 的 ALLOWED_CORES 一致。
const ALLOWED_CORES: [&str; 3] = ["mihomo", "mihomo-alpha", "mihomo-smart"];

pub fn is_valid_core_name(core: &str) -> bool {
    ALLOWED_CORES.contains(&core)
}

/// 会话管理员状态缓存（Windows）。
#[cfg(target_os = "windows")]
static SESSION_ADMIN_STATUS: OnceLock<Mutex<Option<bool>>> = OnceLock::new();

#[cfg(target_os = "windows")]
fn session_admin_status_lock() -> &'static Mutex<Option<bool>> {
    SESSION_ADMIN_STATUS.get_or_init(|| Mutex::new(None))
}

pub async fn init_admin_status() {
    #[cfg(target_os = "windows")]
    {
        let guard = session_admin_status_lock();
        let mut g = match guard.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if g.is_none() {
            *g = Some(
                crate::admin::check_admin_privileges()
                    .await
                    .unwrap_or(false),
            );
        }
    }
}

pub fn get_session_admin_status() -> bool {
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
    #[cfg(target_os = "windows")]
    {
        session_admin_status_lock()
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(false)
    }
}

/// 从 `config.yaml` 取内核名，默认 `mihomo`。
async fn core_name<R: Runtime>(app: &AppHandle<R>) -> String {
    crate::config::app::get_app_config_value(app, false)
        .await
        .ok()
        .and_then(|c| {
            c.get("core")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "mihomo".to_string())
}

fn core_path_for(core: &str) -> PathBuf {
    paths::core_path(core)
}

/// 校验内核路径：禁止目录穿越、危险字符，且必须在内核目录内。
pub fn validate_core_path(core_path: &Path) -> Result<(), String> {
    let raw = core_path.to_string_lossy();
    if raw.contains("..") {
        return Err("Invalid core path: directory traversal detected".into());
    }

    let basename = core_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let dangerous = [
        ';', '&', '|', '`', '$', '(', ')', '{', '}', '[', ']', '<', '>', '\'', '"', '\\',
    ];
    if basename.chars().any(|c| dangerous.contains(&c)) {
        return Err("Invalid core path: contains dangerous characters".into());
    }

    let expected_dir = paths::core_dir();
    // 规范化比较：路径必须在 expected_dir 内或等于 expected_dir（与 TS 的 startsWith 一致）
    let normalized = normalize_path(core_path);
    let expected = normalize_path(&expected_dir);
    if normalized != expected && !normalized.starts_with(&expected) {
        return Err("Invalid core path: not in expected directory".into());
    }
    Ok(())
}

fn normalize_path(p: &Path) -> PathBuf {
    // 简易规范化：去掉 `.` 组件，保留 `..`（前面已验证不含 `..`）
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

async fn read_core_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let core = core_name(app).await;
    Ok(core_path_for(&core))
}

pub async fn check_mihomo_core_permissions<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        return crate::admin::check_admin_privileges().await;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let core_path = read_core_path(app).await?;
        let meta = std::fs::metadata(&core_path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok((meta.mode() & 0o4000) != 0 && meta.uid() == 0)
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            Ok(false)
        }
    }
}

/// 检查是否存在高权限内核（对照 `checkHighPrivilegeCore`）。
pub async fn check_high_privilege_core<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let core_path = read_core_path(app).await?;
    log::info!("Checking high privilege core: {}", core_path.display());

    #[cfg(target_os = "windows")]
    {
        if !core_path.exists() {
            log::info!("Core file does not exist");
            return Ok(false);
        }
        if check_high_privilege_mihomo_process().await {
            log::info!("Found high privilege mihomo process running");
            return Ok(true);
        }
        let is_admin = crate::admin::check_admin_privileges().await?;
        log::info!("Current process admin privileges: {is_admin}");
        Ok(is_admin)
    }

    #[cfg(not(target_os = "windows"))]
    {
        log::info!("Non-Windows platform, skipping high privilege core check");
        let _ = core_path;
        Ok(false)
    }
}

#[cfg(target_os = "windows")]
async fn check_high_privilege_mihomo_process() -> bool {
    let exes = ["mihomo.exe", "mihomo-alpha.exe", "mihomo-smart.exe"];

    let stdout = match Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()
        .await
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => {
            log::error!("Failed to list processes via tasklist: {e}");
            return false;
        }
    };

    let mut candidate_pids: Vec<String> = Vec::new();
    for line in stdout.lines() {
        // `"image.exe","1234",...`
        if let Some(rest) = line.strip_prefix('"')
            && let Some((image, rest2)) = rest.split_once("\",\"")
        {
            if exes.contains(&image.to_lowercase().as_str()) {
                candidate_pids.push(rest2.split('"').next().unwrap_or("").to_string());
            }
        }
    }

    if candidate_pids.is_empty() {
        log::info!("No mihomo processes found running");
        return false;
    }
    log::info!("Found {} mihomo processes running", candidate_pids.len());

    let pid_args = candidate_pids.join(",");
    let ps = format!(
        "Get-Process -Id {pid_args} -ErrorAction SilentlyContinue | Select-Object Name,Id,Path | ConvertTo-Json -Compress"
    );
    let out = match Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps])
        .output()
        .await
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => {
            log::info!("PowerShell process inspection failed: {e}");
            return false;
        }
    };
    if out.trim().is_empty() {
        return false;
    }

    // name 含 mihomo 且 Path 为 null → 高权限
    let parsed: std::result::Result<Value, _> = serde_json::from_str(&out);
    match parsed {
        Ok(Value::Array(list)) => list.iter().any(|p| {
            p.get("Name")
                .and_then(|n| n.as_str())
                .map(|n| n.to_lowercase().contains("mihomo"))
                .unwrap_or(false)
                && p.get("Path").map(|p| p.is_null()).unwrap_or(false)
        }),
        Ok(p @ Value::Object(_)) => {
            p.get("Name")
                .and_then(|n| n.as_str())
                .map(|n| n.to_lowercase().contains("mihomo"))
                .unwrap_or(false)
                && p.get("Path").map(|p| p.is_null()).unwrap_or(false)
        }
        _ => false,
    }
}

fn shell_escape(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub async fn grant_tun_permissions<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let core = core_name(app).await;
    if !is_valid_core_name(&core) {
        return Err(format!(
            "Invalid core name: {core}. Allowed values: {}",
            ALLOWED_CORES.join(", ")
        ));
    }
    let core_path = core_path_for(&core);
    validate_core_path(&core_path)?;

    #[cfg(target_os = "macos")]
    {
        let escaped = shell_escape(&core_path.to_string_lossy());
        let script = format!(
            "do shell script \"chown root:admin {escaped} && chmod +sx {escaped}\" with administrator privileges"
        );
        let out = Command::new("osascript")
            .args(["-e", &script])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let core_str = core_path.to_string_lossy().to_string();
        let chown = Command::new("pkexec")
            .args(["chown", "root:root", &core_str])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !chown.status.success() {
            return Err("pkexec chown failed".into());
        }
        let chmod = Command::new("pkexec")
            .args(["chmod", "+sx", &core_str])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !chmod.status.success() {
            return Err("pkexec chmod failed".into());
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        Err("Windows platform requires running as administrator".into())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = core_path;
        Ok(())
    }
}

/// `restartAsAdmin(forTun)`：Windows 提权重启，重启前停内核。
#[cfg(target_os = "windows")]
pub async fn restart_as_admin<R: Runtime>(app: AppHandle<R>, for_tun: bool) -> Result<(), String> {
    // 先停内核，避免新旧进程冲突
    log::info!("Stopping core before admin restart...");
    if let Err(e) = crate::core_manager::stop_core(app.clone(), true).await {
        log::warn!("Failed to stop core before restart: {e}");
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    let exe_path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string();
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a != "--admin-restart-for-tun")
        .collect();
    let mut restart_args = args;
    if for_tun {
        restart_args.push("--admin-restart-for-tun".to_string());
    }

    let escaped_exe = exe_path.replace('\'', "''");
    let args_string = restart_args
        .iter()
        .map(|a| a.replace('\'', "''"))
        .collect::<Vec<_>>()
        .join("', '");

    let command = if restart_args.is_empty() {
        format!(
            "powershell -NoProfile -Command \"Start-Sleep -Milliseconds 1000; Start-Process -FilePath '{escaped_exe}' -Verb RunAs\""
        )
    } else {
        format!(
            "powershell -NoProfile -Command \"Start-Sleep -Milliseconds 1000; Start-Process -FilePath '{escaped_exe}' -ArgumentList '{args_string}' -Verb RunAs\""
        )
    };

    log::info!("Restarting as administrator with command {command}");

    // 先启动 PowerShell（等待 1 秒），然后立即退出当前进程
    let _ = Command::new("cmd")
        .args(["/C", &command])
        .spawn()
        .map_err(|e| e.to_string())?;
    log::info!("PowerShell command started, quitting app immediately");
    app.exit(0);
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub async fn restart_as_admin<R: Runtime>(
    _app: AppHandle<R>,
    _for_tun: bool,
) -> Result<(), String> {
    Err("This function is only available on Windows".into())
}

pub async fn request_tun_permissions<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        return crate::permissions::restart_as_admin(app, true).await;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let has = check_mihomo_core_permissions(&app).await?;
        if !has {
            grant_tun_permissions(&app).await?;
        }
        Ok(())
    }
}

/// `showTunPermissionDialog`：返回用户是否选择确认。
pub async fn show_tun_permission_dialog<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    log::info!("Preparing TUN permission dialog...");
    let lang = crate::config::app::get_app_config_value(app, false)
        .await
        .map(|c| {
            c.get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN")
                .to_string()
        })
        .unwrap_or_else(|_| "zh-CN".to_string());

    let title = crate::i18n::t(&lang, "tun.permissions.title");
    let message = crate::i18n::t(&lang, "tun.permissions.message");
    let confirm = crate::i18n::t(&lang, "common.confirm");
    let cancel = crate::i18n::t(&lang, "common.cancel");

    let result = app
        .dialog()
        .message(message)
        .title(title)
        .kind(tauri_plugin_dialog::MessageDialogKind::Warning)
        .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancelCustom(
            confirm.clone(),
            cancel,
        ))
        .blocking_show_with_result();

    let choice = match result {
        tauri_plugin_dialog::MessageDialogResult::Ok => true,
        tauri_plugin_dialog::MessageDialogResult::Custom(s) => s == confirm,
        _ => false,
    };
    log::info!("TUN permission dialog choice: {choice}");
    Ok(choice)
}

/// `showErrorDialog`。
pub async fn show_error_dialog<R: Runtime>(
    app: &AppHandle<R>,
    title: String,
    message: String,
) -> Result<(), String> {
    let lang = crate::config::app::get_app_config_value(app, false)
        .await
        .map(|c| {
            c.get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN")
                .to_string()
        })
        .unwrap_or_else(|_| "zh-CN".to_string());
    let ok = crate::i18n::t(&lang, "common.confirm");

    app.dialog()
        .message(message)
        .title(title)
        .kind(tauri_plugin_dialog::MessageDialogKind::Error)
        .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCustom(ok))
        .blocking_show();
    Ok(())
}

pub async fn check_tun_permissions<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    check_mihomo_core_permissions(app).await
}

pub async fn manual_grant_core_permition<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    grant_tun_permissions(app).await
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn check_tun_permissions_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    check_tun_permissions(&app).await
}

#[tauri::command]
pub async fn grant_tun_permissions_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    grant_tun_permissions(&app).await
}

#[tauri::command]
pub async fn manual_grant_core_permition_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    manual_grant_core_permition(&app).await
}

#[tauri::command]
pub async fn check_admin_privileges_cmd<R: Runtime>(_app: AppHandle<R>) -> Result<bool, String> {
    crate::admin::check_admin_privileges().await
}

#[tauri::command]
pub async fn restart_as_admin_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    restart_as_admin(app, true).await
}

#[tauri::command]
pub async fn check_mihomo_core_permissions_cmd<R: Runtime>(
    app: AppHandle<R>,
) -> Result<bool, String> {
    check_mihomo_core_permissions(&app).await
}

#[tauri::command]
pub async fn request_tun_permissions_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    request_tun_permissions(app).await
}

#[tauri::command]
pub async fn check_high_privilege_core_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    check_high_privilege_core(&app).await
}

#[tauri::command]
pub async fn show_tun_permission_dialog_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    show_tun_permission_dialog(&app).await
}

#[tauri::command]
pub async fn show_error_dialog_cmd<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    message: String,
) -> Result<(), String> {
    show_error_dialog(&app, title, message).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_core_name_whitelist() {
        assert!(is_valid_core_name("mihomo"));
        assert!(is_valid_core_name("mihomo-alpha"));
        assert!(is_valid_core_name("mihomo-smart"));
        assert!(!is_valid_core_name("mihomo.exe"));
        assert!(!is_valid_core_name("../../etc/passwd"));
    }

    #[test]
    fn rejects_dangerous_or_traversal_core_paths() {
        let dir = paths::core_dir();
        let ok = dir.join(format!("mihomo{}", if cfg!(windows) { ".exe" } else { "" }));
        assert!(validate_core_path(&ok).is_ok());

        assert!(validate_core_path(Path::new("/tmp/evil/../mihomo")).is_err());
        assert!(validate_core_path(Path::new("/tmp/evil;rm -rf/mihomo")).is_err());
    }

    #[test]
    fn shell_escape_wraps_in_single_quotes() {
        assert_eq!(shell_escape("a'b"), "'a'\\''b'");
    }
}

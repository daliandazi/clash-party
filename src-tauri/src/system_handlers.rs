//! 剩余的简单处理器（L3 part D）：changeLanguage / setTitleBarOverlay /
//! resetAppConfig / setNativeTheme / createHeapSnapshot / startMonitor。
//!
//! 对照 `src/main/sys/misc.ts`（resetAppConfig / setNativeTheme）、
//! `src/main/utils/ipc.ts`（changeLanguage / setTitleBarOverlay）、
//! `src/main/resolve/trafficMonitor.ts`（startMonitor）。

use tauri::{AppHandle, Manager, Runtime, Theme};

async fn language_of<R: Runtime>(app: &AppHandle<R>) -> String {
    crate::config::app::get_app_config_value(app, false)
        .await
        .map(|c| {
            c.get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN")
                .to_string()
        })
        .unwrap_or_else(|_| "zh-CN".to_string())
}

/// `changeLanguage`：持久化语言 + 重建托盘（Rust i18n 每次从 config 读语言）。
pub async fn change_language<R: Runtime>(app: &AppHandle<R>, lng: String) -> Result<(), String> {
    // 只有语言确实变化时才写配置，避免无谓地触发 appConfigUpdated
    if language_of(app).await != lng {
        crate::config::app::patch_app_config_impl(app, serde_json::json!({ "language": lng }))
            .await?;
    }
    crate::tray::rebuild_tray_menu(app);
    crate::tray::refresh_tray_icon(app);
    Ok(())
}

/// `setNativeTheme`：设置托盘弹窗与编辑器窗口的主题（system → None）。
pub fn set_native_theme<R: Runtime>(app: &AppHandle<R>, theme: String) {
    let tauri_theme = match theme.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    for label in ["popover", "editor"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_theme(tauri_theme);
        }
    }
}

/// `createHeapSnapshot`：no-op，返回空字符串（Node 版写 v8 heap snapshot，Rust 无等价物）。
pub fn create_heap_snapshot() -> String {
    String::new()
}

/// `resetAppConfig`：删除数据目录后重启（延迟执行，避免删到自身）。
pub async fn reset_app_config<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let data_dir = crate::paths::data_dir(app)?;
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let pid = std::process::id();

    #[cfg(target_os = "windows")]
    {
        let data = data_dir.to_string_lossy().to_string();
        let cmd =
            format!("timeout /t 2 /nobreak >nul && rmdir /s /q \"{data}\" && start \"\" \"{exe}\"");
        let _ = tokio::process::Command::new("cmd")
            .args(["/C", &cmd])
            .spawn();
    }

    #[cfg(not(target_os = "windows"))]
    {
        let data = data_dir.to_string_lossy().replace('\'', "'\\''");
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do\n  sleep 0.1\ndone\nrm -rf '{data}'\n{exe} & disown\nexit\n"
        );
        let _ = tokio::process::Command::new("sh")
            .args(["-c", &format!("\"{script}\"")])
            .spawn();
    }

    app.exit(0);
    Ok(())
}

/// `startMonitor`：Windows 上启动 TrafficMonitor（受 showTraffic 配置门控）。
pub async fn start_monitor<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        start_monitor_windows(app).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
async fn start_monitor_windows<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    use tokio::process::Command;

    let data_dir = crate::paths::data_dir(app)?;
    let pid_file = data_dir.join("monitor.pid");

    // 已存在 pid 文件：校验归属后发 SIGINT 清理
    if pid_file.exists() {
        let pid_str = tokio::fs::read_to_string(&pid_file)
            .await
            .unwrap_or_default();
        if let Ok(pid) = pid_str.trim().parse::<u32>()
            && crate::core_process::verify_process_owner(pid, &["TrafficMonitor"]).await
        {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .output()
                .await;
        }
        let _ = tokio::fs::remove_file(&pid_file).await;
    }

    let show_traffic = crate::config::app::get_app_config_value(app, false)
        .await
        .map(|c| {
            c.get("showTraffic")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        })
        .unwrap_or(false);
    if !show_traffic {
        return Ok(());
    }

    let exe = crate::paths::resources_files_dir()
        .join("TrafficMonitor")
        .join("TrafficMonitor.exe");
    let cwd = crate::paths::resources_files_dir().join("TrafficMonitor");
    if !exe.exists() {
        return Ok(());
    }

    let child = Command::new(&exe)
        .current_dir(&cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;

    if let Some(pid) = child.id() {
        let _ = tokio::fs::write(&pid_file, pid.to_string()).await;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn change_language_cmd<R: Runtime>(app: AppHandle<R>, lng: String) -> Result<(), String> {
    change_language(&app, lng).await
}

#[tauri::command]
pub async fn reset_app_config_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    reset_app_config(&app).await
}

#[tauri::command]
pub fn set_title_bar_overlay_cmd(overlay: Option<serde_json::Value>) {
    // 已知限制（审查 m9-08）：Tauri 2 没有等价于 Electron `setTitleBarOverlay`
    // （标题栏 overlay 的颜色/高度/symbolColor 动态更新）的 API，仅有 macOS 专属的
    // `set_title_bar_style`。Windows/Linux 下标题栏 overlay 颜色无法随主题切换更新，暂保持为空。
    let _ = overlay;
}

#[tauri::command]
pub fn set_native_theme_cmd<R: Runtime>(app: AppHandle<R>, theme: String) {
    set_native_theme(&app, theme);
}

#[tauri::command]
pub fn create_heap_snapshot_cmd() -> String {
    create_heap_snapshot()
}

#[tauri::command]
pub async fn start_monitor_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    start_monitor(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_snapshot_is_empty() {
        assert_eq!(create_heap_snapshot(), "");
    }
}

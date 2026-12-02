use std::path::Path;

use serde::Deserialize;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::paths;

const MAIN: &str = "main";

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window(MAIN)
        .ok_or_else(|| "main window not found".to_string())
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    // useDockIcon == false 时：显示主窗口时恢复 Dock（仅 macOS）。
    restore_dock_visibility(app);
}

/// `useDockIcon == false` 时，主窗口显示时恢复 Dock、隐藏时隐藏 Dock（仅 macOS）。
#[cfg(target_os = "macos")]
fn restore_dock_visibility<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(dir) = paths::data_dir(app) {
        let config = crate::app_config::read_app_config(&paths::app_config_path(&dir));
        if !config.use_dock_icon() {
            let _ = app.set_dock_visibility(true);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn restore_dock_visibility<R: Runtime>(_app: &AppHandle<R>) {}

#[cfg(target_os = "macos")]
pub fn hide_dock_if_configured<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(dir) = paths::data_dir(app) {
        let config = crate::app_config::read_app_config(&paths::app_config_path(&dir));
        if !config.use_dock_icon() {
            let _ = app.set_dock_visibility(false);
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn hide_dock_if_configured<R: Runtime>(_app: &AppHandle<R>) {}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TriggerConfig {
    trigger_main_window_behavior: Option<String>,
}

/// 读 config.yaml 中的 triggerMainWindowBehavior；缺省值与 template.ts 一致为 "show"。
fn read_trigger_behavior(config_path: &Path) -> String {
    std::fs::read_to_string(config_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<TriggerConfig>(&s).ok())
        .and_then(|c| c.trigger_main_window_behavior)
        .unwrap_or_else(|| "show".to_string())
}

/// 与 `src/main/window.ts` 的 triggerMainWindow 相同：force 或 toggle 模式下才会隐藏可见窗口。
fn should_hide(force: bool, behavior: &str, visible: bool) -> bool {
    visible && (force || behavior == "toggle")
}

#[tauri::command]
pub fn show_main_window<R: Runtime>(app: AppHandle<R>) {
    show_main(&app);
}

#[tauri::command]
pub fn hide_main_window<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    main_window(&app)?.hide().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn trigger_main_window<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<(), String> {
    trigger_main(&app, force)
}

/// 快捷键：与 Electron `triggerMainWindow(true)` 一致。
pub fn trigger_main_window_force<R: Runtime>(app: &AppHandle<R>) {
    let _ = trigger_main(app, Some(true));
}

/// 托盘左键点击：与 Electron `triggerMainWindow()`（无 force）一致。
pub fn trigger_main_window_from_tray<R: Runtime>(app: &AppHandle<R>) {
    let _ = trigger_main(app, None);
}

fn trigger_main<R: Runtime>(app: &AppHandle<R>, force: Option<bool>) -> Result<(), String> {
    let w = main_window(app)?;
    let behavior = read_trigger_behavior(&paths::app_config_path(&paths::data_dir(app)?));
    let visible = w.is_visible().unwrap_or(false);
    if should_hide(force.unwrap_or(false), &behavior, visible) {
        w.hide().map_err(|e| e.to_string())?;
        hide_dock_if_configured(app);
        Ok(())
    } else {
        show_main(app);
        Ok(())
    }
}

#[tauri::command]
pub fn set_always_on_top<R: Runtime>(app: AppHandle<R>, on_top: bool) -> Result<(), String> {
    main_window(&app)?
        .set_always_on_top(on_top)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn is_always_on_top<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    main_window(&app)?
        .is_always_on_top()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_devtools<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    main_window(&app)?.open_devtools();
    Ok(())
}

/// 走 ExitRequested/Exit 事件，确保 node-backend 清理（停内核、关系统代理）后再重启。
#[tauri::command]
pub fn relaunch_app<R: Runtime>(app: AppHandle<R>) {
    app.request_restart();
}

#[tauri::command]
pub fn quit_app<R: Runtime>(app: AppHandle<R>) {
    app.exit(0);
}

#[tauri::command]
pub async fn get_node_ws_port() -> Result<u16, String> {
    // HTTP 端口就绪时 WS 端口一定已上报（见 sidecar）
    get_node_backend_port().await?;
    crate::sidecar::get_ws_port().ok_or_else(|| "Node backend ws port not available".into())
}

#[tauri::command]
pub async fn get_node_backend_port() -> Result<u16, String> {
    for _ in 0..50 {
        if let Some(port) = crate::sidecar::get_port() {
            return Ok(port);
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    Err("Node backend port not available after 10s".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_hides_only_visible_window_in_toggle_or_force_mode() {
        assert!(should_hide(false, "toggle", true));
        assert!(should_hide(true, "show", true));
        assert!(!should_hide(false, "show", true));
        assert!(!should_hide(true, "toggle", false));
    }

    #[test]
    fn reads_trigger_behavior_with_show_as_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        assert_eq!(read_trigger_behavior(&path), "show");

        std::fs::write(
            &path,
            "triggerMainWindowBehavior: toggle\nsysProxy:\n  enable: false\n",
        )
        .unwrap();
        assert_eq!(read_trigger_behavior(&path), "toggle");

        std::fs::write(&path, "sysProxy:\n  enable: false\n").unwrap();
        assert_eq!(read_trigger_behavior(&path), "show");

        std::fs::write(&path, ": not yaml [").unwrap();
        assert_eq!(read_trigger_behavior(&path), "show");
    }
}

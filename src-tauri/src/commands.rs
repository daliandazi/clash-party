use std::path::Path;

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

use crate::paths;

const MAIN: &str = "main";

/// 主窗口按需创建：日常操作都在托盘弹窗里，只有从设置打开完整页面时才需要它，
/// 不在启动时加载能省下一个 WebView（实测约 140 MB）。配置取自 tauri.conf.json（create: false）。
fn ensure_main_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    if let Some(w) = app.get_webview_window(MAIN) {
        return Ok(w);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .ok_or_else(|| "main window config not found".to_string())?;
    let w = tauri::WebviewWindowBuilder::from_config(app, &config)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    crate::glass::apply(&w);
    Ok(w)
}

/// 关闭主窗口：直接销毁而不是隐藏，释放它的 WebView 进程（约 80 MB）。
/// 主窗口只在打开完整页面时用，下次打开会按需重建（见 `ensure_main_window`）。
/// 托盘弹窗才是常驻界面，不受影响。
pub fn close_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.destroy();
    }
    crate::events::set_window_visible(MAIN, false);
    hide_dock_if_configured(app);
}

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Result<WebviewWindow<R>, String> {
    app.get_webview_window(MAIN)
        .ok_or_else(|| "main window not found".to_string())
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(w) = ensure_main_window(app) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    crate::events::set_window_visible(MAIN, true);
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
    close_main(&app);
    Ok(())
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

fn trigger_main<R: Runtime>(app: &AppHandle<R>, force: Option<bool>) -> Result<(), String> {
    let w = ensure_main_window(app)?;
    let behavior = read_trigger_behavior(&paths::app_config_path(&paths::data_dir(app)?));
    let visible = w.is_visible().unwrap_or(false);
    if should_hide(force.unwrap_or(false), &behavior, visible) {
        close_main(app);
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

/// 走 ExitRequested/Exit 事件，确保内核和系统代理清理后再重启。
#[tauri::command]
pub fn relaunch_app<R: Runtime>(app: AppHandle<R>) {
    app.request_restart();
}

#[tauri::command]
pub fn quit_app<R: Runtime>(app: AppHandle<R>) {
    app.exit(0);
}

/// 从托盘弹窗打开主窗口的某个页面：显示主窗口并让主窗口跳转到指定路由。
#[tauri::command]
pub fn navigate_main_window<R: Runtime>(app: AppHandle<R>, route: String) {
    // 主窗口可能刚创建、前端还没加载完：用 URL hash 直接打开目标页，已加载时再发事件
    let fresh = app.get_webview_window(MAIN).is_none();
    show_main(&app);
    crate::popover::hide(&app);
    if fresh {
        if let Some(w) = app.get_webview_window(MAIN)
            && let Ok(mut url) = w.url()
        {
            url.set_fragment(Some(route.trim_start_matches('#')));
            let _ = w.navigate(url);
        }
    } else {
        let _ = app.emit_to(MAIN, "popoverNavigate", route);
    }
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

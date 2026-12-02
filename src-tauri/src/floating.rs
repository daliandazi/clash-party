//! 悬浮窗（阶段 3b）。
//!
//! `floating` 窗口在 tauri.conf.json 里已定义（visible: false），行为对齐
//! `src/main/resolve/floatingWindow.ts`：显示/隐藏窗口，并写 `patchAppConfig({showFloatingWindow})`。
//! 窗口位置记忆暂不实现。

use serde_json::json;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::{events, tray};

const FLOATING: &str = "floating";

fn floating_visible<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window(FLOATING)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

fn app_config_path<R: Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    crate::paths::data_dir(app)
        .map(|d| crate::paths::app_config_path(&d))
        .unwrap_or_default()
}

/// 显示悬浮窗（对齐 showFloatingWindow 的 show 分支）。
#[tauri::command]
pub fn show_floating_window<R: Runtime>(app: AppHandle<R>) {
    if let Some(w) = app.get_webview_window(FLOATING) {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 关闭悬浮窗（对齐 closeFloatingWindow）：隐藏窗口；托盘被禁用时强制恢复托盘，
/// 同时写 `disableTray: false`。
#[tauri::command]
pub async fn close_floating_window<R: Runtime>(app: AppHandle<R>) {
    close_floating_window_inner(&app).await;
}

/// 切换悬浮窗（对齐 triggerFloatingWindow）：可见则关，不可见则开，并同步写配置。
#[tauri::command]
pub async fn trigger_floating_window<R: Runtime>(app: AppHandle<R>) {
    if floating_visible(&app) {
        let _ =
            crate::config::app::patch_app_config_impl(&app, json!({ "showFloatingWindow": false }))
                .await;
        close_floating_window_inner(&app).await;
    } else {
        let _ =
            crate::config::app::patch_app_config_impl(&app, json!({ "showFloatingWindow": true }))
                .await;
        if let Some(w) = app.get_webview_window(FLOATING) {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

async fn close_floating_window_inner<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(FLOATING) {
        let _ = w.hide();
    }
    let config = crate::app_config::read_app_config(&app_config_path(app));
    if config.disable_tray() {
        // 先禁用 disableTray 再显示托盘，与 Electron 的 showTrayIcon + patchAppConfig 等价
        let _ =
            crate::config::app::patch_app_config_impl(app, json!({ "disableTray": false })).await;
        crate::tray::show_tray_icon(app.clone()).unwrap_or(());
    }
}

/// 在悬浮窗上弹出托盘同款菜单（对齐 showContextMenu 的 menu.popup()）。
#[tauri::command]
pub fn show_context_menu<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) {
    tray::popup(&app, &window);
}

/// 前端 `ipcSend('updateFloatingWindow')` 路由过来：向悬浮窗发配置更新事件。
#[tauri::command]
pub fn update_floating_window<R: Runtime>(app: AppHandle<R>) {
    events::notify_to(&app, FLOATING, "controledMihomoConfigUpdated");
    events::notify_to(&app, FLOATING, "appConfigUpdated");
}

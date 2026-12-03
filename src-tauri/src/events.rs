//! Rust → 前端事件：与 node-backend `broadcastEvent` 同名事件。
//!
//! 前端 `bridge.on/removeListener` 在 Tauri 模式下除了订阅 node WS，还用
//! `window.__TAURI__.event.listen(channel, ...)` 监听同名事件，因此 Rust 直接用
//! `app.emit(channel, ())` 就能送达。payload 固定为空，前端 handler 以 `({}, ...args)` 调用。

use tauri::{AppHandle, Emitter, Runtime};

pub fn notify<R: Runtime, S: AsRef<str>>(app: &AppHandle<R>, channel: S) {
    let _ = app.emit(channel.as_ref(), ());
}

/// 向指定 label 的窗口发事件。
pub fn notify_to<R: Runtime, S: AsRef<str>>(app: &AppHandle<R>, label: &str, channel: S) {
    let _ = app.emit_to(label, channel.as_ref(), ());
}

/// 前端 `send(channel)` 的事件型通道（原经 Node WS 广播给自己和悬浮窗）。
///
/// 前端在 importLocalBackup 等操作后主动 `ipcSend('appConfigUpdated')` 等，触发托盘重建
/// 并广播给所有窗口；这里结合两者：刷新托盘 + 广播事件。
#[tauri::command]
pub fn emit_config_event<R: Runtime>(app: AppHandle<R>, channel: String) {
    if matches!(
        channel.as_str(),
        "appConfigUpdated"
            | "controledMihomoConfigUpdated"
            | "profileConfigUpdated"
            | "groupsUpdated"
    ) {
        crate::tray::rebuild_tray_menu(&app);
        crate::tray::refresh_tray_icon(&app);
    }
    notify(&app, channel);
}

// ---------------------------------------------------------------------------
// 全局 AppHandle（供需要 long-lived AppHandle 的后台任务用，如 mihomo 事件流）
// ---------------------------------------------------------------------------

static APP_HANDLE: std::sync::Mutex<Option<tauri::AppHandle>> = std::sync::Mutex::new(None);

/// 记录全局 AppHandle（在 `lib.rs::run` 的 setup 里调用）。
pub fn set_app_handle(app: &tauri::AppHandle) {
    if let Ok(mut g) = APP_HANDLE.lock() {
        *g = Some(app.clone());
    }
}

/// 取全局 AppHandle；未设置时返回 None。
pub fn latest_app_handle() -> Option<tauri::AppHandle> {
    APP_HANDLE.lock().ok().and_then(|g| g.clone())
}

// ---------------------------------------------------------------------------
// 界面可见性：界面看不见时不往 WebView 推高频数据（流量、连接、日志），避免后台耗电和卡顿
// ---------------------------------------------------------------------------

static UI_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_ui_visible(visible: bool) {
    UI_VISIBLE.store(visible, std::sync::atomic::Ordering::Relaxed);
}

pub fn ui_visible() -> bool {
    UI_VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
}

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

//! 应用级命令。界面只有托盘弹窗（popover.rs）和按需打开的编辑器窗口（editor.rs），
//! 旧主窗口与悬浮窗已删除（2026-12-08）。

use tauri::{AppHandle, Runtime};

/// 走 ExitRequested/Exit 事件，确保内核和系统代理清理后再重启。
#[tauri::command]
pub fn relaunch_app<R: Runtime>(app: AppHandle<R>) {
    app.request_restart();
}

#[tauri::command]
pub fn quit_app<R: Runtime>(app: AppHandle<R>) {
    app.exit(0);
}

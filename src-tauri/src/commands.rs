use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command]
pub fn hide_main_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

#[tauri::command]
pub fn close_main_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.close();
    }
}

#[tauri::command]
pub fn toggle_main_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

#[tauri::command]
pub fn show_floating_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("floating") {
        let _ = w.show();
    }
}

#[tauri::command]
pub fn hide_floating_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("floating") {
        let _ = w.hide();
    }
}

#[tauri::command]
pub fn set_always_on_top(app: AppHandle, label: String, on_top: bool) {
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.set_always_on_top(on_top);
    }
}

#[tauri::command]
pub fn minimize_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
}

#[tauri::command]
pub fn maximize_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_maximized().unwrap_or(false) {
            let _ = w.unmaximize();
        } else {
            let _ = w.maximize();
        }
    }
}

#[tauri::command]
pub fn open_devtools(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        w.open_devtools();
    }
}

#[tauri::command]
pub fn relaunch_app(app: AppHandle) {
    tauri::process::restart(&app.env());
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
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

#[tauri::command]
pub async fn open_external(url: String) -> Result<(), String> {
    open::that(&url).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_path(path: String) -> Result<(), String> {
    open::that(&path).map_err(|e| e.to_string())
}

mod sidecar;
mod commands;
mod glass;
mod tray;

use tauri::Manager;

pub fn run() {
    env_logger::init();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            commands::show_main_window,
            commands::hide_main_window,
            commands::close_main_window,
            commands::toggle_main_window,
            commands::show_floating_window,
            commands::hide_floating_window,
            commands::set_always_on_top,
            commands::minimize_window,
            commands::maximize_window,
            commands::open_devtools,
            commands::relaunch_app,
            commands::quit_app,
            commands::get_node_backend_port,
            commands::open_external,
            commands::open_path,
            glass::liquid_glass_enabled,
        ])
        .setup(|app| {
            let app_handle = app.handle().clone();
            tray::setup_tray(&app_handle)?;

            if let Some(w) = app.get_webview_window("main") {
                glass::apply(&w);
            }

            let app_for_sidecar = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                sidecar::start_node_backend(&app_for_sidecar).await;
            });

            let app_for_fallback = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                if let Some(w) = app_for_fallback.get_webview_window("main") {
                    if !w.is_visible().unwrap_or(true) {
                        log::info!("Fallback: showing main window after timeout");
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                }
            });

            Ok(())
        });

    builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                // 应用退出时发 SIGTERM 给 node-backend，让它做清理
                // (停内核、关系统代理)，等价于 Electron lifecycle.ts 的 cleanupBeforeExit
                sidecar::stop_node_backend();
            }
        });
}

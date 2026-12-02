mod commands;
mod files;
mod fsutil;
mod glass;
mod paths;
mod sidecar;
mod system;
mod tray;

use std::time::Duration;

use tauri::Manager;

/// 退出时等待 node-backend 清理的上限；Node 侧 helper 超时为 750ms。
const NODE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

pub fn run() {
    env_logger::init();
    let builder = tauri::Builder::default()
        // single-instance 必须最先注册
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            commands::show_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_process::init())
        .invoke_handler(tauri::generate_handler![
            commands::show_main_window,
            commands::hide_main_window,
            commands::trigger_main_window,
            commands::show_floating_window,
            commands::hide_floating_window,
            commands::set_always_on_top,
            commands::is_always_on_top,
            commands::open_devtools,
            commands::relaunch_app,
            commands::quit_app,
            commands::get_node_backend_port,
            system::get_version,
            system::get_platform,
            system::read_text_file,
            system::pick_files,
            system::open_data_file,
            glass::liquid_glass_enabled,
            files::get_rule_str,
            files::set_rule_str,
            files::get_override,
            files::set_override,
            files::get_profile_str,
            files::read_theme,
            files::write_theme,
            files::read_image_data_url,
            files::get_interfaces,
            files::get_work_file_str,
            files::set_work_file_str,
        ])
        .on_window_event(|window, event| {
            // 与 Electron 版一致：关闭主窗口只是隐藏，托盘仍可唤回
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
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
                tokio::time::sleep(Duration::from_secs(6)).await;
                if let Some(w) = app_for_fallback.get_webview_window("main")
                    && !w.is_visible().unwrap_or(true)
                {
                    log::info!("Fallback: showing main window after timeout");
                    commands::show_main(&app_for_fallback);
                }
            });

            Ok(())
        });

    builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                // 让 node-backend 停内核、关系统代理，等价于 Electron lifecycle.ts 的 cleanupBeforeExit
                sidecar::stop_node_backend(NODE_SHUTDOWN_TIMEOUT);
            }
        });
}

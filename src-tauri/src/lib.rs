mod app_config;
mod commands;
mod events;
mod files;
mod floating;
mod fsutil;
mod glass;
mod i18n;
mod node_client;
mod pac;
mod paths;
mod rust_bridge;
mod shortcut;
mod sidecar;
mod sysproxy;
mod system;
mod tray;

use std::time::Duration;

use tauri::Manager;

/// 退出时等待 node-backend 清理的上限；Node 侧 helper 超时为 750ms。
const NODE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

pub fn run() {
    env_logger::init();
    // 必须在创建任何 reqwest Client 之前安装；重复安装返回 Err，可忽略
    let _ = rustls::crypto::ring::default_provider().install_default();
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
            commands::set_always_on_top,
            commands::is_always_on_top,
            commands::open_devtools,
            commands::relaunch_app,
            commands::quit_app,
            commands::get_node_backend_port,
            commands::get_node_ws_port,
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
            tray::show_tray_icon,
            tray::close_tray_icon,
            tray::update_tray_icon,
            tray::update_tray_icon_immediate,
            tray::tray_traffic_icon,
            tray::update_tray_menu,
            tray::copy_env,
            shortcut::register_shortcut,
            floating::show_floating_window,
            floating::close_floating_window,
            floating::trigger_floating_window,
            floating::show_context_menu,
            floating::update_floating_window,
            sysproxy::trigger_sys_proxy_checked,
        ])
        .on_window_event(|window, event| {
            // 与 Electron 版一致：关闭主窗口只是隐藏，托盘仍可唤回
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
                commands::hide_dock_if_configured(window.app_handle());
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            tray::setup_tray(&app_handle)?;

            if let Some(w) = app.get_webview_window("main") {
                glass::apply(&w);
            }

            // 阶段 4a：启动 rust-bridge 反向通道，拿到端口/token 后再启动 node-backend。
            let app_for_sidecar = app_handle.clone();
            let app_for_bridge = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                match rust_bridge::start(app_for_bridge).await {
                    Ok((port, token)) => {
                        sidecar::set_rust_bridge(port, token);
                        sidecar::start_node_backend(&app_for_sidecar).await;
                    }
                    Err(e) => {
                        log::error!("Failed to start rust-bridge: {e}");
                        // 仍继续启动 node（proxy 相关功能退化，但不阻碍其它流程）
                        sidecar::start_node_backend(&app_for_sidecar).await;
                    }
                }
            });

            // 订阅 node 事件（影响托盘的 channel 重建菜单/刷新图标）。
            node_client::subscribe_events(app_handle.clone());

            // 启动时注册全局快捷键，并按 showFloatingWindow 决定是否显示悬浮窗。
            let app_for_shortcuts = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                shortcut::init_shortcuts(app_for_shortcuts.clone()).await;
                if show_floating_at_startup(&app_for_shortcuts) {
                    floating::show_floating_window(app_for_shortcuts);
                }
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
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // 阶段 4a：系统代理已由 Rust 接管，先关系统代理（force，helper 超时 750ms），
                // 再让 node-backend 停内核，等价于 Electron lifecycle.ts 的 cleanupBeforeExit。
                if let Ok(data_dir) = paths::data_dir(app) {
                    tauri::async_runtime::block_on(async move {
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_millis(1200),
                            sysproxy::cleanup_on_exit(data_dir),
                        )
                        .await;
                    });
                }
                sidecar::stop_node_backend(NODE_SHUTDOWN_TIMEOUT);
            }
        });
}

/// 启动时 `showFloatingWindow == true` 则显示悬浮窗。
fn show_floating_at_startup<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    match paths::data_dir(app) {
        Ok(dir) => {
            app_config::read_app_config(&paths::app_config_path(&dir)).show_floating_window()
        }
        Err(_) => false,
    }
}

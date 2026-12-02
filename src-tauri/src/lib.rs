#![recursion_limit = "512"]

mod age;
mod app_config;
mod commands;
mod config;
mod events;
mod factory;
mod files;
mod floating;
mod fsutil;
mod glass;
mod i18n;
mod merge;
mod mihomo_api;
mod node_client;
mod pac;
mod paths;
mod rust_bridge;
mod shortcut;
mod sidecar;
mod sysproxy;
mod system;
mod template;
mod tray;
mod yaml;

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
            config::app::get_app_config,
            config::app::patch_app_config,
            config::mihomo::get_controled_mihomo_config,
            config::mihomo::patch_controled_mihomo_config,
            config::mihomo::set_controled_mihomo_ports,
            config::profile::get_profile_config,
            config::profile::set_profile_config,
            config::profile::get_profile_item,
            config::profile::get_current_profile_item,
            config::profile::update_profile_item,
            config::profile::remove_profile_item,
            config::overrides::get_override_config,
            config::overrides::set_override_config,
            config::overrides::get_override_item,
            config::overrides::add_override_item,
            config::overrides::remove_override_item,
            config::overrides::update_override_item,
            config::plugin::get_plugin_config,
            config::plugin::get_plugin_item,
            config::plugin::add_plugin_item,
            config::plugin::update_plugin_item,
            config::plugin::patch_plugin_item,
            config::plugin::remove_plugin_item,
            config::profile::add_profile_item,
            config::profile::set_profile_str,
            config::profile::change_current_profile,
            config::profile::create_profile,
            config::profile::convert_mrs_ruleset,
            config::profile::upsert_plugin_profile,
            config::profile::remove_plugin_profile_content,
            config::overrides::create_override,
            mihomo_api::mihomo_version_cmd,
            mihomo_api::get_mihomo_runtime_config_cmd,
            mihomo_api::patch_mihomo_config_cmd,
            mihomo_api::mihomo_close_connection_cmd,
            mihomo_api::mihomo_close_all_connections_cmd,
            mihomo_api::mihomo_rules_cmd,
            mihomo_api::mihomo_rules_disable_cmd,
            mihomo_api::mihomo_proxies_cmd,
            mihomo_api::mihomo_groups_cmd,
            mihomo_api::mihomo_proxy_providers_cmd,
            mihomo_api::mihomo_update_proxy_providers_cmd,
            mihomo_api::mihomo_rule_providers_cmd,
            mihomo_api::mihomo_update_rule_providers_cmd,
            mihomo_api::mihomo_change_proxy_cmd,
            mihomo_api::mihomo_unfixed_proxy_cmd,
            mihomo_api::mihomo_upgrade_geo_cmd,
            mihomo_api::mihomo_proxy_delay_cmd,
            mihomo_api::mihomo_group_delay_cmd,
            mihomo_api::mihomo_upgrade_cmd,
            mihomo_api::mihomo_upgrade_ui_cmd,
            mihomo_api::mihomo_hot_reload_config_cmd,
            mihomo_api::mihomo_smart_group_weights_cmd,
            mihomo_api::mihomo_smart_flush_cache_cmd,
            mihomo_api::sys_proxy_status_cmd,
            mihomo_api::tun_status_cmd,
            mihomo_api::get_tray_icon_status_cmd,
            factory::generate_profile,
            factory::get_runtime_config_cmd,
            factory::get_runtime_config_str_cmd,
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
            events::set_app_handle(&app_handle);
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

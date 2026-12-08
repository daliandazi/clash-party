#![recursion_limit = "512"]

mod admin;
mod age;
mod app_config;
mod app_log;
mod auto_proxy_switch;
mod autorun;
mod backup;
mod commands;
mod config;
mod core_health;
mod core_log;
mod core_manager;
mod core_process;
mod delay_cache;
mod dns;
mod editor;
mod events;
mod factory;
mod files;
mod floating;
mod fsutil;
mod gist;
mod github;
mod glass;
mod i18n;
mod icon;
mod init;
mod merge;
mod mihomo_api;
mod misc;
mod network;
mod network_watch;
mod pac;
mod paths;
mod permissions;
mod plugin;
mod popover;
mod port_fallback;
mod profile_updater;
mod runtime_health;
mod shortcut;
mod ssid;
mod sysproxy;
mod system;
mod system_handlers;
mod template;
mod theme;
mod timers;
mod traffic_stats;
mod tray;
mod updater;
mod yaml;

use tauri::Manager;

/// 退出清理的最长时间，超过就强制结束进程。
const EXIT_WATCHDOG: std::time::Duration = std::time::Duration::from_secs(3);

/// 启动时按配置恢复系统代理。内核起不来时不开（开了也连不上），只在配置为关闭时清理残留。
async fn restore_sys_proxy_on_startup<R: tauri::Runtime>(app: &tauri::AppHandle<R>, core_ok: bool) {
    let Ok(data_dir) = paths::data_dir(app) else {
        return;
    };
    let enable = app_config::read_app_config(&paths::app_config_path(&data_dir))
        .sys_proxy
        .enable;
    if !sys_proxy_startup_action(enable, core_ok) {
        return;
    }
    let result = if enable {
        // 与手动开启同一路径：先确认内核在 mixed-port 监听
        sysproxy::trigger_sys_proxy_checked_inner(app, true).await
    } else {
        sysproxy::trigger_sys_proxy(data_dir, false, false, None).await
    };
    match result {
        Ok(()) => log::info!("System proxy restored on startup (enable={enable})"),
        Err(e) => log::warn!("Restore system proxy on startup failed: {e}"),
    }
    tray::refresh_tray_icon(app);
}

/// 启动时是否要调用 triggerSysProxy：配置开启且内核正常时开启；配置关闭时总是关闭一次。
fn sys_proxy_startup_action(enable: bool, core_ok: bool) -> bool {
    !enable || core_ok
}

pub fn run() {
    // 必须在创建任何 reqwest Client 之前安装；重复安装返回 Err，可忽略
    let _ = rustls::crypto::ring::default_provider().install_default();
    let builder = tauri::Builder::default()
        // single-instance 必须最先注册
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            commands::show_main(app);
            // 打开 .cpx 文件（open-file / second-instance）→ 向渲染层发 openPluginFile 事件。
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                plugin::file::emit_open_plugin_file(&app_handle, &argv).await;
            });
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
            commands::navigate_main_window,
            system::get_version,
            system::get_platform,
            system::read_text_file,
            system::pick_files,
            system::open_data_file,
            glass::liquid_glass_enabled,
            popover::hide_popover,
            editor::open_editor,
            editor::close_editor,
            traffic_stats::query_traffic,
            traffic_stats::clear_traffic,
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
            config::overrides::get_smart_override_content,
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
            mihomo_api::mihomo_groups_compact_cmd,
            mihomo_api::mihomo_proxy_providers_cmd,
            mihomo_api::mihomo_update_proxy_providers_cmd,
            mihomo_api::mihomo_rule_providers_cmd,
            mihomo_api::mihomo_update_rule_providers_cmd,
            mihomo_api::mihomo_change_proxy_cmd,
            mihomo_api::mihomo_unfixed_proxy_cmd,
            mihomo_api::mihomo_upgrade_geo_cmd,
            mihomo_api::mihomo_proxy_delay_cmd,
            mihomo_api::mihomo_group_delay_cmd,
            mihomo_api::mihomo_group_delay_batch_cmd,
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
            core_manager::restart_core_cmd,
            core_manager::has_core_process_cmd,
            core_manager::core_uptime_secs_cmd,
            core_manager::quit_without_core_cmd,
            profile_updater::add_profile_updater_cmd,
            profile_updater::remove_profile_updater_cmd,
            auto_proxy_switch::get_auto_proxy_switch_state_cmd,
            auto_proxy_switch::restart_auto_proxy_switch_cmd,
            auto_proxy_switch::run_auto_proxy_switch_check_cmd,
            autorun::check_auto_run_cmd,
            autorun::enable_auto_run_cmd,
            autorun::disable_auto_run_cmd,
            permissions::check_tun_permissions_cmd,
            permissions::grant_tun_permissions_cmd,
            permissions::manual_grant_core_permition_cmd,
            permissions::check_admin_privileges_cmd,
            permissions::restart_as_admin_cmd,
            permissions::check_mihomo_core_permissions_cmd,
            permissions::request_tun_permissions_cmd,
            permissions::check_high_privilege_core_cmd,
            permissions::show_tun_permission_dialog_cmd,
            permissions::show_error_dialog_cmd,
            misc::open_uwp_tool_cmd,
            misc::setup_firewall_cmd,
            backup::webdav_backup_cmd,
            backup::webdav_restore_cmd,
            backup::list_webdav_backups_cmd,
            backup::webdav_delete_cmd,
            backup::reinit_webdav_backup_scheduler_cmd,
            backup::export_local_backup_cmd,
            backup::import_local_backup_cmd,
            gist::get_gist_url_cmd,
            gist::generate_gist_age_key_pair_cmd,
            gist::export_gist_age_secret_key_cmd,
            plugin::index::preview_plugin,
            plugin::index::install_plugin,
            plugin::index::login_plugin,
            plugin::index::remove_plugin,
            plugin::index::update_plugin_profile,
            plugin::index::resolve_patch_plugin_item,
            theme::resolve_themes_cmd,
            theme::fetch_themes_cmd,
            theme::import_themes_cmd,
            theme::apply_theme_cmd,
            github::fetch_mihomo_tags_cmd,
            github::install_specific_mihomo_core_cmd,
            github::clear_mihomo_version_cache_cmd,
            updater::check_update_cmd,
            updater::download_and_install_update_cmd,
            network::fetch_ip_info_cmd,
            network::measure_latency_cmd,
            network::get_image_data_url_cmd,
            icon::get_app_name_cmd,
            icon::get_icon_data_url_cmd,
            system_handlers::change_language_cmd,
            system_handlers::set_title_bar_overlay_cmd,
            system_handlers::reset_app_config_cmd,
            system_handlers::set_native_theme_cmd,
            system_handlers::create_heap_snapshot_cmd,
            system_handlers::start_monitor_cmd,
            events::emit_config_event,
            events::set_stream_subscription,
            delay_cache::get_delay_history,
        ])
        .on_window_event(|window, event| {
            // 关闭主窗口：真正销毁（不再只是隐藏），释放 WebView 进程的内存；
            // 托盘弹窗是常驻界面，需要时主窗口按需重建
            if let tauri::WindowEvent::CloseRequested { .. } = event
                && window.label() == "main"
            {
                crate::events::set_window_visible("main", false);
                commands::hide_dock_if_configured(window.app_handle());
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            events::set_app_handle(&app_handle);
            paths::init_data_dir(&app_handle);
            // 应用日志写文件（data/logs/app-日期.log），越早越好
            if let Ok(dir) = paths::data_dir(&app_handle) {
                app_log::init(&dir);
            }
            // 读回上次的测速结果（首次打开弹窗就能看到延迟）
            if let Ok(dir) = paths::data_dir(&app_handle) {
                delay_cache::init(&dir);
                // 流量统计在 Rust 里常驻记录，界面开不开都记（缺省开启）
                let cfg = crate::app_config::read_app_config(&paths::app_config_path(&dir));
                traffic_stats::init(&dir, cfg.enable_traffic_logger());
            }
            // 必须在托盘等读取配置之前：Electron 版配置较新时导入
            crate::init::import_electron_config_if_newer(&app_handle);
            tray::setup_tray(&app_handle)?;
            // 托盘弹窗启动时就建好并隐藏，点开时只需定位和显示
            if let Err(e) = popover::create(&app_handle) {
                log::error!("create popover window failed: {e}");
            }

            // 阶段 4a：启动 rust-bridge 反向通道，拿到端口/token 后再启动 node-backend。
            // L2：Rust 初始化（建目录/默认配置/迁移，对应 Node 的 initBasic），完成后驱动内核启动。
            let app_for_init = app_handle.clone();
            let app_for_core = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::init::init_basic(&app_for_init).await {
                    log::error!("initBasic failed: {e}");
                }

                core_manager::begin_core_initialization();
                // 启动前预填充会话管理员状态（决定 Windows 命名管道的 admin/user 前缀）。
                crate::admin::init_session_admin_status().await;
                let admin_restart_app = app_for_core.clone();
                let start_result = core_manager::start_core_for_startup(app_for_core.clone()).await;
                let can_start = start_result.is_ok();
                if let Err(e) = start_result {
                    log::error!("Core startup failed: {e}");
                    // 参照 Electron 版：内核启动失败会向用户弹错误框，但不会把阶段置为
                    // Blocked（安全检查和内核启动是两个独立环节，失败后仍允许手动重试）。
                    let lang = crate::config::app::get_app_config_value(&app_for_core, false)
                        .await
                        .map(|c| {
                            c.get("language")
                                .and_then(|v| v.as_str())
                                .unwrap_or("zh-CN")
                                .to_string()
                        })
                        .unwrap_or_else(|_| "zh-CN".to_string());
                    let title = crate::i18n::t(&lang, "mihomo.error.coreStartFailed");
                    let _ = permissions::show_error_dialog(&app_for_core, title, e).await;
                }
                // 内核启动失败不应进入 Blocked（Blocked 只用于安全校验失败，而 Rust
                // 当前没有独立的安全校验环节；对照 TS 的 finally { completeCoreInitialization(true) }）。
                core_manager::complete_core_initialization(true);

                // 按配置恢复系统代理（对照 TS init() 的 triggerSysProxy(sysProxy.enable)）。
                // 迁移时漏了这一步：配置里 sysProxy.enable=true、界面显示「已连接」，
                // 但系统代理实际没开，浏览器流量不走代理（只剩 TUN，DNS 被别的软件接管时就打不开）。
                // 关闭时也调用一次，清掉上次异常退出残留的系统代理。
                let app_for_sysproxy = app_for_core.clone();
                tauri::async_runtime::spawn(async move {
                    restore_sys_proxy_on_startup(&app_for_sysproxy, can_start).await;
                });
                // 对照 TS 启动流程的 startMonitor()（仅 Windows 流量监控进程，其他平台为空操作）
                let app_for_monitor = app_for_core.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = crate::system_handlers::start_monitor(&app_for_monitor).await;
                });

                if can_start {
                    // 提权重启后的 TUN 开启 / 启动时 TUN 权限校验（对照 TS 的
                    // checkAdminRestartForTun，post-core-start Promise.allSettled）。
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) =
                            crate::permissions::check_admin_restart_for_tun(&admin_restart_app)
                                .await
                        {
                            log::error!("checkAdminRestartForTun failed: {e}");
                        }
                    });
                    // 核心就绪后启动附属服务（L3：订阅更新 / 自动切换 / 运行时诊断），
                    // 对照 startup.ts 的 Promise.allSettled。
                    let app_for_updater = app_for_core.clone();
                    tauri::async_runtime::spawn(async move {
                        crate::profile_updater::init_profile_updater(&app_for_updater).await;
                    });
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = crate::auto_proxy_switch::start_auto_proxy_switch().await {
                            log::warn!("startAutoProxySwitch failed: {e}");
                        }
                    });
                    tauri::async_runtime::spawn(async move {
                        crate::runtime_health::start_runtime_diagnostics().await;
                    });
                    tauri::async_runtime::spawn(async move {
                        // L3 part B：WebDAV 定时备份改由 Rust 驱动（对照 startup.ts）
                        crate::backup::init_webdav_backup_scheduler(&app_for_core).await;
                    });
                }
            });

            // 启动时注册全局快捷键，并按 showFloatingWindow 决定是否显示悬浮窗。
            let app_for_shortcuts = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                shortcut::init_shortcuts(app_for_shortcuts.clone()).await;
                if show_floating_at_startup(&app_for_shortcuts) {
                    floating::show_floating_window(app_for_shortcuts);
                }
            });

            // 阶段 4b：Rust 开启 SSID 监听（Node 的 init() 不再被 Tauri 调用）。
            let app_for_ssid = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                ssid::start_ssid_check(app_for_ssid).await;
            });

            // L3：resume 检测（墙钟跳变启发式，近似 powerMonitor.on('resume')）。
            runtime_health::start_resume_watcher();

            // 网络切换（换 Wi-Fi / 断网重连）后内核可能还绑着旧网卡，探测不通就重启内核
            network_watch::start(app_handle.clone());
            // 内核「假活」检测：进程在但转发不动时自动重启（带日志）
            core_health::start(app_handle.clone());

            Ok(())
        });

    builder
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // 关窗口（code 为 None）不退出：这是托盘应用，只有点「退出」（app.exit，code 为 Some）才退
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                api.prevent_exit();
                return;
            }
            if let tauri::RunEvent::Exit = event {
                // 先把还在内存里的流量统计写盘（几 KB，同步写）
                crate::traffic_stats::flush_now();
                // 兜底：退出清理无论卡在哪（2026-12-04 实测点退出后主线程永久阻塞），
                // 3 秒后强制停内核并结束进程，保证「退出」一定能退出。
                std::thread::spawn(|| {
                    std::thread::sleep(EXIT_WATCHDOG);
                    log::warn!("Exit cleanup did not finish in {EXIT_WATCHDOG:?}, forcing exit");
                    crate::core_manager::kill_core_now();
                    std::process::exit(0);
                });
                // Rust 自己管理内核与系统代理。退出清理：停内核（含 recoverDNS）与关系统
                // 代理并发执行，共用单个 1200ms 预算（对照 cleanupBeforeExit 的
                // withTimeout(Promise.allSettled(...), 1200)），避免串行叠加到 ~4.2s。
                if let Ok(data_dir) = paths::data_dir(app) {
                    tauri::async_runtime::block_on(async move {
                        let app_for_exit = app.clone();
                        let stop = tokio::spawn(async move {
                            let _ = crate::core_manager::stop_core_for_exit(app_for_exit).await;
                        });
                        let proxy = tokio::spawn(async move {
                            sysproxy::cleanup_on_exit(data_dir).await;
                        });
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_millis(1200),
                            async move {
                                let _ = stop.await;
                                let _ = proxy.await;
                            },
                        )
                        .await;
                    });
                }
                // 原来这一步没有超时，是退出卡死的位置；进程马上结束，定时器本来也会随之消失
                tauri::async_runtime::block_on(async {
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_millis(300),
                        runtime_health::stop_runtime_diagnostics(),
                    )
                    .await;
                });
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

#[cfg(test)]
mod startup_tests {
    use super::sys_proxy_startup_action;

    #[test]
    fn restores_sys_proxy_per_config() {
        // 配置开启 + 内核正常：开启系统代理
        assert!(sys_proxy_startup_action(true, true));
        // 配置开启但内核没起来：不开（开了也连不上）
        assert!(!sys_proxy_startup_action(true, false));
        // 配置关闭：总是关一次，清掉上次异常退出残留
        assert!(sys_proxy_startup_action(false, true));
        assert!(sys_proxy_startup_action(false, false));
    }
}

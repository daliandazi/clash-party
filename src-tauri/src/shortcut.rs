//! 全局快捷键（阶段 3b）。
//!
//! 前端生成的是 Electron accelerator 字符串（`Ctrl`、`Shift`、`Command`、`Super`、
//! `Alt`，以及 `numadd` 等小键盘写法）。这里把 Electron 写法转成 `global-hotkey`
//! 能解析的格式（`tauri-plugin-global-shortcut` 底层用它），再按 action 注册。

use serde_json::json;
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tauri_plugin_notification::NotificationExt;

use crate::app_config::{self, AppConfig};
use crate::{events, i18n, paths, tray};

// ---------------------------------------------------------------------------
// 纯函数：Electron accelerator → global-hotkey accelerator
// ---------------------------------------------------------------------------

/// 把 Electron 加速键 token 转成 global-hotkey 能解析的 key 名。
///
/// global-hotkey 的 `parse_key` 大小写不敏感，并且已经接受 `NUMPADADD`/`NUMADD`/
/// `NUMPLUS`、`NUMPADSUBTRACT`/`NUMSUBTRACT`、`NUMPADMULTIPLY`/`NUMMULTIPLY`、
/// `NUMPADDIVIDE`/`NUMDIVIDE`、`NUMPADDECIMAL`/`NUMDECIMAL`。但前端为了适配 Electron
/// 生成的是 `numadd`/`numsub`/`nummult`/`numdiv`/`numdec`，其中 `numsub`、`numdec` 等
/// 不在 global-hotkey 的别名表里，需要先展开成它认识的写法。
fn map_key_token(token: &str) -> String {
    match token.to_ascii_lowercase().as_str() {
        "numadd" => "NumAdd".to_string(),
        "numsub" => "NumSubtract".to_string(),
        "nummult" => "NumMultiply".to_string(),
        "numdiv" => "NumDivide".to_string(),
        "numdec" => "NumDecimal".to_string(),
        "num0" => "Num0".to_string(),
        "num1" => "Num1".to_string(),
        "num2" => "Num2".to_string(),
        "num3" => "Num3".to_string(),
        "num4" => "Num4".to_string(),
        "num5" => "Num5".to_string(),
        "num6" => "Num6".to_string(),
        "num7" => "Num7".to_string(),
        "num8" => "Num8".to_string(),
        "num9" => "Num9".to_string(),
        _ => token.to_string(),
    }
}

/// Electron accelerator 字符串 → global-hotkey accelerator 字符串。
///
/// 修饰键（`Ctrl`/`Control`、`Shift`、`Command`、`Super`、`Alt`/`Option`）和分隔符
/// `+` 两边写法一致，原样保留；只有小键盘等 key token 需要改写。
pub fn to_tauri_accelerator(accelerator: &str) -> String {
    accelerator
        .split('+')
        .map(|token| map_key_token(token.trim()))
        .collect::<Vec<_>>()
        .join("+")
}

// ---------------------------------------------------------------------------
// 快捷键注册
// ---------------------------------------------------------------------------

struct ShortcutSpec<'a> {
    action: &'a str,
    get: fn(&AppConfig) -> Option<String>,
}

const SHORTCUT_SPECS: &[ShortcutSpec<'static>] = &[
    ShortcutSpec {
        action: "showWindowShortcut",
        get: |c| c.show_window_shortcut.clone(),
    },
    ShortcutSpec {
        action: "showFloatingWindowShortcut",
        get: |c| c.show_floating_window_shortcut.clone(),
    },
    ShortcutSpec {
        action: "triggerSysProxyShortcut",
        get: |c| c.trigger_sys_proxy_shortcut.clone(),
    },
    ShortcutSpec {
        action: "triggerTunShortcut",
        get: |c| c.trigger_tun_shortcut.clone(),
    },
    ShortcutSpec {
        action: "ruleModeShortcut",
        get: |c| c.rule_mode_shortcut.clone(),
    },
    ShortcutSpec {
        action: "globalModeShortcut",
        get: |c| c.global_mode_shortcut.clone(),
    },
    ShortcutSpec {
        action: "directModeShortcut",
        get: |c| c.direct_mode_shortcut.clone(),
    },
    ShortcutSpec {
        action: "quitWithoutCoreShortcut",
        get: |c| c.quit_without_core_shortcut.clone(),
    },
    ShortcutSpec {
        action: "restartAppShortcut",
        get: |c| c.restart_app_shortcut.clone(),
    },
    ShortcutSpec {
        action: "copyEnvShortcut",
        get: |c| c.copy_env_shortcut.clone(),
    },
];

fn shortcut_for_action(config: &AppConfig, action: &str) -> Option<String> {
    SHORTCUT_SPECS
        .iter()
        .find(|s| s.action == action)
        .and_then(|s| (s.get)(config))
        .filter(|v| !v.is_empty())
}

/// m7-06：判断 action 是否是已知快捷键动作（供 register_shortcut 拒绝未知 action）。
pub fn is_known_action(action: &str) -> bool {
    SHORTCUT_SPECS.iter().any(|s| s.action == action)
}

/// 读取 config.yaml 并返回各 action 当前配置的非空快捷键。
fn configured_shortcuts<R: Runtime>(app: &AppHandle<R>) -> AppConfig {
    match paths::data_dir(app) {
        Ok(dir) => app_config::read_app_config(&paths::app_config_path(&dir)),
        Err(_) => AppConfig::default(),
    }
}

fn language<R: Runtime>(app: &AppHandle<R>) -> String {
    configured_shortcuts(app).language().to_string()
}

fn notify<R: Runtime>(app: &AppHandle<R>, key: &str) {
    // m7-07：与 TS 一致，通知始终弹（缺 locale key 时至少显示原始 key），而不是静默丢弃。
    let title = i18n::t(&language(app), key);
    let _ = app.notification().builder().title(title).show();
}

async fn action_handler<R: Runtime>(app: &AppHandle<R>, action: &str) {
    match action {
        "showWindowShortcut" => {
            // 与 shortcut.ts 一致：triggerMainWindow(true)
            crate::commands::trigger_main_window_force(app);
        }
        "showFloatingWindowShortcut" => {
            let _ = crate::floating::trigger_floating_window(app.clone()).await;
        }
        "triggerSysProxyShortcut" => {
            let config = configured_shortcuts(app);
            let enable = !config.sys_proxy.enable;
            // m7-01：与 shortcut.ts 一致走 checked 路径；开启前确认内核在 mixed-port 监听，
            // 失败时不改配置、不启用系统代理，并如实弹通知（而不是指向死端口导致断网）。
            match crate::sysproxy::trigger_sys_proxy_checked_inner(app, enable).await {
                Ok(()) => {
                    let ok = crate::config::app::patch_app_config_impl(
                        app,
                        json!({ "sysProxy": { "enable": enable } }),
                    )
                    .await
                    .is_ok();
                    if ok {
                        notify(
                            app,
                            if enable {
                                "common.notification.systemProxyEnabled"
                            } else {
                                "common.notification.systemProxyDisabled"
                            },
                        );
                        events::notify(app, "appConfigUpdated");
                    }
                }
                Err(e) => {
                    log::warn!("Failed to trigger system proxy via shortcut: {e}");
                    let _ = app.notification().builder().title(e).show();
                }
            }
            tray::rebuild_tray_menu(app);
            tray::refresh_tray_icon(app);
        }
        "triggerTunShortcut" => {
            let mihomo = {
                match paths::data_dir(app) {
                    Ok(dir) => app_config::read_mihomo_config(&dir.join("mihomo.yaml")),
                    Err(_) => app_config::MihomoConfig::default(),
                }
            };
            let enable = !mihomo.tun_enabled();
            let patch = if enable {
                json!({ "tun": { "enable": true }, "dns": { "enable": true } })
            } else {
                json!({ "tun": { "enable": false } })
            };
            let ok = crate::config::mihomo::patch_controled_mihomo_config_impl(app, patch)
                .await
                .is_ok();
            if ok {
                notify(
                    app,
                    if enable {
                        "common.notification.tunEnabled"
                    } else {
                        "common.notification.tunDisabled"
                    },
                );
                // 与 shortcut.ts 一致：主窗口发 controledMihomoConfigUpdated，悬浮窗发 appConfigUpdated。
                events::notify(app, "controledMihomoConfigUpdated");
            }
            tray::rebuild_tray_menu(app);
            tray::refresh_tray_icon(app);
        }
        "ruleModeShortcut" | "globalModeShortcut" | "directModeShortcut" => {
            let mode = match action {
                "globalModeShortcut" => "global",
                "directModeShortcut" => "direct",
                _ => "rule",
            };
            let _ = crate::config::mihomo::patch_controled_mihomo_config_impl(
                app,
                json!({ "mode": mode }),
            )
            .await;
            notify(
                app,
                match mode {
                    "global" => "common.notification.globalMode",
                    "direct" => "common.notification.directMode",
                    _ => "common.notification.ruleMode",
                },
            );
            events::notify(app, "controledMihomoConfigUpdated");
            tray::rebuild_tray_menu(app);
            tray::refresh_tray_icon(app);
        }
        "quitWithoutCoreShortcut" => {
            if let Some(h) = crate::events::latest_app_handle() {
                crate::core_manager::quit_without_core(h).await;
            }
        }
        "restartAppShortcut" => {
            app.request_restart();
        }
        "copyEnvShortcut" => {
            let shell_type = if cfg!(windows) { "powershell" } else { "bash" };
            let _ = crate::tray::copy_env(app.clone(), shell_type.to_string());
            notify(app, "common.notification.copyEnvSuccess");
        }
        _ => {}
    }
}

/// 注销 old（非空时），再按 action 注册 new。new 为空直接返回 true；注册失败返回 Ok(false)。
#[tauri::command]
pub async fn register_shortcut<R: Runtime>(
    app: AppHandle<R>,
    old_shortcut: Option<String>,
    new_shortcut: Option<String>,
    action: String,
) -> Result<bool, String> {
    // m7-06：未知 action 直接报错（与 TS 的 throw new Error('Unknown action') 一致），
    // 避免把拼写错误的 action 注册成一个什么都不做的死热键。
    if !is_known_action(&action) {
        return Err(format!("Unknown action: {action}"));
    }

    let old = old_shortcut.unwrap_or_default();
    let new = new_shortcut.unwrap_or_default();

    let gs = app.global_shortcut();
    if !old.is_empty() {
        let _ = gs.unregister(to_tauri_accelerator(&old).as_str());
    }
    if new.is_empty() {
        return Ok(true);
    }

    let accelerator = to_tauri_accelerator(&new);
    let app_for_handler = app.clone();
    let action_for_handler = action.clone();
    gs.on_shortcut(accelerator.as_str(), move |_app, _shortcut, event| {
        if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
            let app = app_for_handler.clone();
            let action = action_for_handler.clone();
            tauri::async_runtime::spawn(async move {
                action_handler(&app, &action).await;
            });
        }
    })
    .map(|_| true)
    .map_err(|e| e.to_string())
    .or(Ok(false))
}

/// 启动时注册 config.yaml 中所有非空的 `*Shortcut`（对应 `initShortcut`）。
pub async fn init_shortcuts<R: Runtime>(app: AppHandle<R>) {
    let config = configured_shortcuts(&app);
    for spec in SHORTCUT_SPECS {
        if let Some(acc) = shortcut_for_action(&config, spec.action) {
            let _ = register_shortcut(app.clone(), None, Some(acc), spec.action.to_string()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_command_shift_a() {
        assert_eq!(to_tauri_accelerator("Command+Shift+A"), "Command+Shift+A");
    }

    #[test]
    fn converts_ctrl_alt_f1() {
        assert_eq!(to_tauri_accelerator("Ctrl+Alt+F1"), "Ctrl+Alt+F1");
    }

    #[test]
    fn converts_super_numadd() {
        // numadd 是 global-hotkey 已知别名（NUMADD），宽展成 NumAdd 也等价
        assert_eq!(to_tauri_accelerator("Super+numadd"), "Super+NumAdd");
    }

    #[test]
    fn converts_alt_space() {
        assert_eq!(to_tauri_accelerator("Alt+Space"), "Alt+Space");
    }

    #[test]
    fn converts_shift_up() {
        assert_eq!(to_tauri_accelerator("Shift+Up"), "Shift+Up");
    }

    #[test]
    fn maps_numpad_tokens_that_electron_uses() {
        assert_eq!(to_tauri_accelerator("numsub"), "NumSubtract");
        assert_eq!(to_tauri_accelerator("Ctrl+nummult"), "Ctrl+NumMultiply");
        assert_eq!(to_tauri_accelerator("Ctrl+numdiv"), "Ctrl+NumDivide");
        assert_eq!(to_tauri_accelerator("Ctrl+numdec"), "Ctrl+NumDecimal");
        assert_eq!(to_tauri_accelerator("Ctrl+numadd"), "Ctrl+NumAdd");
    }

    #[test]
    fn keeps_num_digit_aliases() {
        assert_eq!(to_tauri_accelerator("num0"), "Num0");
        assert_eq!(to_tauri_accelerator("Alt+num7"), "Alt+Num7");
    }

    #[test]
    fn trim_spaces_and_preserve_plain_keys() {
        assert_eq!(to_tauri_accelerator("Ctrl + Shift + A"), "Ctrl+Shift+A");
        assert_eq!(to_tauri_accelerator("F5"), "F5");
    }

    #[test]
    fn resolves_shortcut_from_config_per_action() {
        let cfg = AppConfig {
            show_window_shortcut: Some("Command+Shift+A".into()),
            copy_env_shortcut: Some("Ctrl+Alt+E".into()),
            ..Default::default()
        };
        assert_eq!(
            shortcut_for_action(&cfg, "showWindowShortcut"),
            Some("Command+Shift+A".to_string())
        );
        assert_eq!(
            shortcut_for_action(&cfg, "copyEnvShortcut"),
            Some("Ctrl+Alt+E".to_string())
        );
        assert_eq!(shortcut_for_action(&cfg, "ruleModeShortcut"), None);
        assert_eq!(shortcut_for_action(&cfg, "unknownAction"), None);
    }

    #[test]
    fn empty_shortcut_is_treated_as_unset() {
        let cfg = AppConfig {
            show_window_shortcut: Some("".into()),
            ..Default::default()
        };
        assert_eq!(shortcut_for_action(&cfg, "showWindowShortcut"), None);
    }

    #[test]
    fn unknown_action_is_rejected() {
        // m7-06：十个已知 action 都接受，未知的拼写错误/空串必须拒绝。
        for a in [
            "showWindowShortcut",
            "showFloatingWindowShortcut",
            "triggerSysProxyShortcut",
            "triggerTunShortcut",
            "ruleModeShortcut",
            "globalModeShortcut",
            "directModeShortcut",
            "quitWithoutCoreShortcut",
            "restartAppShortcut",
            "copyEnvShortcut",
        ] {
            assert!(is_known_action(a), "{a} 应该已知");
        }
        assert!(!is_known_action("bogusAction"));
        assert!(!is_known_action(""));
    }
}

//! 托盘图标：状态图标、tooltip、点击打开弹窗。
//!
//! 没有右键菜单，所有操作都在弹窗里；只读字段直接读 `config.yaml` / `mihomo.yaml`。

use std::path::Path;

use base64::Engine as _;
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Runtime};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::app_config::{self, AppConfig, TrayIconStatus};
use crate::{i18n, paths};

const TRAY_ID: &str = "main-tray";

/// 在托盘图标下打开弹窗（再次启动 App、按快捷键时用；托盘点击走 on_tray_icon_event）。
/// 拿不到图标位置（托盘被隐藏）时贴在主屏右上角。
pub fn show_popover<R: Runtime>(app: &AppHandle<R>) {
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| m.scale_factor())
        .unwrap_or(1.0);
    let icon = app
        .tray_by_id(TRAY_ID)
        .and_then(|t| t.rect().ok().flatten())
        .map(|r| crate::popover::rect_to_px(&r, scale))
        .unwrap_or_else(|| fallback_icon_rect(app));
    crate::popover::show_at(app, icon);
}

/// 托盘图标位置未知时的兜底：主屏右上角一个图标大小的矩形。
fn fallback_icon_rect<R: Runtime>(app: &AppHandle<R>) -> crate::popover::PxRect {
    let (w, scale) = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| (m.size().width as f64, m.scale_factor()))
        .unwrap_or((1440.0, 1.0));
    crate::popover::PxRect {
        x: w - 60.0 * scale,
        y: 0.0,
        w: 22.0 * scale,
        h: 24.0 * scale,
    }
}

/// 快捷键：可见就收起，否则打开（不受「刚失焦收起」的防抖影响）。
pub fn toggle_popover<R: Runtime>(app: &AppHandle<R>) {
    if crate::popover::is_visible(app) {
        crate::popover::hide(app);
    } else {
        show_popover(app);
    }
}

const ICON_TEMPLATE: &[u8] = include_bytes!("../../resources/iconTemplate.png");

#[cfg(not(target_os = "macos"))]
const ICON_WHITE: &[u8] = include_bytes!("../../resources/icon.png");
const ICON_BLUE: &[u8] = include_bytes!("../../resources/icon_blue.png");
const ICON_GREEN: &[u8] = include_bytes!("../../resources/icon_green.png");
const ICON_RED: &[u8] = include_bytes!("../../resources/icon_red.png");

// ---------------------------------------------------------------------------
// 纯函数（单测覆盖）
// ---------------------------------------------------------------------------

/// 与 `tray.ts` 的 `copyEnv` 完全一致的文本格式。
pub fn env_text(env_type: &str, proxy_url: &str) -> String {
    match env_type {
        "bash" => {
            format!("export https_proxy={proxy_url} http_proxy={proxy_url} all_proxy={proxy_url}")
        }
        "cmd" => format!("set http_proxy={proxy_url}\r\nset https_proxy={proxy_url}"),
        "powershell" => {
            format!("$env:HTTP_PROXY=\"{proxy_url}\"; $env:HTTPS_PROXY=\"{proxy_url}\"")
        }
        "fish" => format!(
            "set -x http_proxy {proxy_url}; set -x https_proxy {proxy_url}; set -x all_proxy {proxy_url}"
        ),
        "nushell" => format!(
            "$env.HTTP_PROXY = \"{proxy_url}\"; $env.HTTPS_PROXY = \"{proxy_url}\"; $env.ALL_PROXY = \"{proxy_url}\""
        ),
        _ => String::new(),
    }
}

/// 自定义图标状态键：red 需要 tun，blue 需要 sysProxy，green 需要 tun，white 需要 off。
fn custom_icon_key(status: TrayIconStatus) -> &'static str {
    match status {
        TrayIconStatus::Blue => "sysProxy",
        TrayIconStatus::Green => "tun",
        TrayIconStatus::Red => "tun",
        TrayIconStatus::White => "off",
    }
}

/// 与 `getCustomTrayIconForStatus` 一致：先取状态专属图标，red 再回退 sysProxy，最后回退通用图标。
pub fn custom_icon_for_status(config: &AppConfig, status: TrayIconStatus) -> Option<String> {
    let icon_key = custom_icon_key(status);
    let specific = match icon_key {
        "off" => config.custom_tray_icons.off.as_ref(),
        "sysProxy" => config.custom_tray_icons.sys_proxy.as_ref(),
        "tun" => config.custom_tray_icons.tun.as_ref(),
        _ => None,
    };
    if let Some(v) = specific.filter(|s| !s.is_empty()) {
        return Some(v.clone());
    }
    if status == TrayIconStatus::Red
        && let Some(v) = config
            .custom_tray_icons
            .sys_proxy
            .as_ref()
            .filter(|s| !s.is_empty())
    {
        return Some(v.clone());
    }
    config.custom_tray_icon().map(|s| s.to_string())
}

/// tooltip 里的模式标签。
fn mode_label(lang: &str, mode: &str) -> String {
    let key = match mode {
        "global" => "tray.globalMode",
        "direct" => "tray.directMode",
        _ => "tray.ruleMode",
    };
    i18n::t(lang, key)
}

/// 托盘状态图标。macOS：未开代理用模板图（随菜单栏深浅色自适应），
/// 开了系统代理 / TUN 用对应颜色的 png（蓝=系统代理，绿=TUN，红=两者），与 Electron 版一致。
/// 之前 macOS 一律返回模板图，开代理后图标不变。
fn icon_bytes(status: TrayIconStatus) -> &'static [u8] {
    #[cfg(target_os = "macos")]
    {
        match status {
            TrayIconStatus::White => ICON_TEMPLATE,
            TrayIconStatus::Blue => ICON_BLUE,
            TrayIconStatus::Green => ICON_GREEN,
            TrayIconStatus::Red => ICON_RED,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        match status {
            TrayIconStatus::White => ICON_WHITE,
            TrayIconStatus::Blue => ICON_BLUE,
            TrayIconStatus::Green => ICON_GREEN,
            TrayIconStatus::Red => ICON_RED,
        }
    }
}

/// 彩色图不能当模板图（模板图会被系统染成单色）。
pub fn icon_is_template(status: TrayIconStatus) -> bool {
    cfg!(target_os = "macos") && status == TrayIconStatus::White
}

fn set_status_icon<R: Runtime>(tray: &tauri::tray::TrayIcon<R>, status: TrayIconStatus) {
    let Some(img) = image_from_bytes(icon_bytes(status)) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        let _ = tray.set_icon_with_as_template(Some(img), icon_is_template(status));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = tray.set_icon(Some(img));
    }
}

fn image_from_bytes(bytes: &[u8]) -> Option<tauri::image::Image<'static>> {
    tauri::image::Image::from_bytes(bytes).ok()
}

/// 解析自定义图标（`data:image/...;base64,` 或文件路径），失败返回 None。
///
/// m7-03 说明：`tauri::image::Image::from_bytes` 通过 `image` 的 `image-png`/`image-ico`
/// feature 支持 PNG 与 ICO 解码（ICO 已可用）。但 ICNS 不在其中，且无 `sips` 等系统命令可
/// 以在不引入重依赖的情况下转码；所以 `.icns` 目前仍会静默失败回退到内置图标（与 Electron
/// 的 createMacIconImage 相比是已知缺口）。m7-04/05：`tauri::image::Image` 没有 resize /
/// 多 scale representation 接口，HiDPI 多尺度与 16pt 缩放均未实现，暂保持原样。
fn load_custom_icon(source: &str) -> Option<tauri::image::Image<'static>> {
    let bytes: Vec<u8> = if let Some(rest) = source.strip_prefix("data:image/") {
        let b64 = rest.split(',').nth(1)?;
        base64::engine::general_purpose::STANDARD.decode(b64).ok()?
    } else {
        let path = Path::new(source);
        if !path.exists() {
            return None;
        }
        std::fs::read(path).ok()?
    };
    tauri::image::Image::from_bytes(&bytes).ok()
}

// ---------------------------------------------------------------------------
// 运行时状态
// ---------------------------------------------------------------------------

/// macOS 流量图标由前端 `trayIconUpdate` 推送时置 true；此后状态刷新不再覆盖图标。
static MAC_TRAFFIC_ICON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn mac_traffic_icon_enabled() -> bool {
    MAC_TRAFFIC_ICON.load(std::sync::atomic::Ordering::Relaxed)
}

fn set_mac_traffic_icon(enabled: bool) {
    MAC_TRAFFIC_ICON.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// 配置读取
// ---------------------------------------------------------------------------

fn load_config<R: Runtime>(
    app: &AppHandle<R>,
) -> (
    AppConfig,
    app_config::MihomoConfig,
    app_config::ProfileConfig,
) {
    let Ok(data_dir) = paths::data_dir(app) else {
        return (
            AppConfig::default(),
            app_config::MihomoConfig::default(),
            app_config::ProfileConfig::default(),
        );
    };
    let app_cfg = app_config::read_app_config(&paths::app_config_path(&data_dir));
    let mihomo_cfg = app_config::read_mihomo_config(&data_dir.join("mihomo.yaml"));
    let profile_cfg = app_config::read_profile_config(&paths::profile_config_path(&data_dir));
    (app_cfg, mihomo_cfg, profile_cfg)
}

// ---------------------------------------------------------------------------
// 托盘初始化
// ---------------------------------------------------------------------------

pub fn setup_tray<R: Runtime>(app: &AppHandle<R>) -> Result<(), Box<dyn std::error::Error>> {
    let config = app_config::read_app_config(&paths::app_config_path(&paths::data_dir(app)?));
    if config.disable_tray() {
        return Ok(());
    }

    // 托盘只由这里创建（tauri.conf.json 不声明 trayIcon），否则配置里的托盘会抢先
    // 占用 TRAY_ID，这里的点击监听不会注册
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        // 已创建过（重复调用 setup）就只刷新，避免重复注册监听器
        let _ = tray.set_visible(true);
        refresh_tray_icon(app);
        return Ok(());
    }

    let status = if config.disable_tray_icon_color() {
        TrayIconStatus::White
    } else {
        current_status(app)
    };
    let image = image_from_bytes(icon_bytes(status)).ok_or("tray icon load failed")?;

    // 没有右键菜单：弹窗就是整个 app 的界面，左右键都打开 / 收起弹窗
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .icon(image)
        .show_menu_on_left_click(false);

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(icon_is_template(status));
    }

    let tray = builder.build(app)?;

    tray.on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left | MouseButton::Right,
            button_state: tauri::tray::MouseButtonState::Up,
            rect,
            ..
        } = event
        {
            let app = tray.app_handle().clone();
            // 托盘事件的矩形是物理像素
            let scale = app
                .primary_monitor()
                .ok()
                .flatten()
                .map(|m| m.scale_factor())
                .unwrap_or(1.0);
            crate::popover::toggle(&app, crate::popover::rect_to_px(&rect, scale));
        }
    });

    if cfg!(target_os = "macos") && !config.use_dock_icon() {
        let _ = app.set_dock_visibility(false);
    }

    refresh_tray_icon(app);
    Ok(())
}

fn current_status<R: Runtime>(app: &AppHandle<R>) -> TrayIconStatus {
    let (cfg, mihomo, _) = load_config(app);
    app_config::calculate_tray_icon_status(cfg.sys_proxy.enable, mihomo.tun_enabled())
}

// ---------------------------------------------------------------------------
// 图标刷新
// ---------------------------------------------------------------------------

pub fn refresh_tray_icon<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let (config, mihomo, _) = load_config(app);
    let status =
        app_config::calculate_tray_icon_status(config.sys_proxy.enable, mihomo.tun_enabled());

    // 自定义图标
    if let Some(source) = custom_icon_for_status(&config, status)
        && let Some(img) = load_custom_icon(&source)
    {
        let _ = tray.set_icon(Some(img));
        let _ = tray.set_tooltip(Some(build_tooltip(&config, &mihomo, true)));
        return;
    }

    // macOS 流量图标开启时由 trayIconUpdate 负责
    #[cfg(target_os = "macos")]
    {
        if mac_traffic_icon_enabled() {
            let _ = tray.set_tooltip(Some(build_tooltip(&config, &mihomo, false)));
            return;
        }
    }

    let final_status = if config.disable_tray_icon_color() {
        TrayIconStatus::White
    } else {
        status
    };
    set_status_icon(&tray, final_status);
    let _ = tray.set_tooltip(Some(build_tooltip(&config, &mihomo, false)));
}

/// 用显式传入的模式/sysproxy/tun 状态构造 tooltip，供 `refresh_tray_icon` 与
/// `update_tray_icon_immediate` 共用（immediate 不会重新读内核状态，要用传入的布尔值）。
fn build_tooltip_with_state(
    config: &AppConfig,
    mode: &str,
    sys_proxy_enabled: bool,
    tun_enabled: bool,
    custom: bool,
) -> String {
    let lang = config.language();
    let mode = mode_label(lang, mode);
    let on = i18n::t(lang, "tray.tooltip.enabled");
    let off = i18n::t(lang, "tray.tooltip.disabled");
    let mut lines = vec![
        format!("{}: {mode}", i18n::t(lang, "tray.tooltip.mode")),
        format!(
            "{}: {}",
            i18n::t(lang, "tray.systemProxy"),
            if sys_proxy_enabled { &on } else { &off }
        ),
        format!(
            "{}: {}",
            i18n::t(lang, "tray.tun"),
            if tun_enabled { &on } else { &off }
        ),
    ];
    if custom {
        lines.push(i18n::t(lang, "tray.tooltip.customIcon"));
    }
    let mut out = String::from("Clash Party");
    for l in lines {
        out.push('\n');
        out.push_str(&l);
    }
    out
}

fn build_tooltip(config: &AppConfig, mihomo: &app_config::MihomoConfig, custom: bool) -> String {
    build_tooltip_with_state(
        config,
        mihomo.mode(),
        config.sys_proxy.enable,
        mihomo.tun_enabled(),
        custom,
    )
}

/// mihomo traffic 流更新托盘 tooltip（非 Linux），与 TS `mihomoTraffic` 的 tray.setToolTip 一致。
pub fn set_traffic_tooltip<R: Runtime>(app: &AppHandle<R>, up: f64, down: f64) {
    if cfg!(target_os = "linux") {
        return;
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let tooltip = crate::mihomo_api::format_traffic_tooltip(up, down);
    let _ = tray.set_tooltip(Some(tooltip));
}

// ---------------------------------------------------------------------------
// 前端路由过来的 channel 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn update_tray_icon<R: Runtime>(app: AppHandle<R>) {
    refresh_tray_icon(&app);
}

#[tauri::command]
pub fn update_tray_icon_immediate<R: Runtime>(
    app: AppHandle<R>,
    sys_proxy_enabled: bool,
    tun_enabled: bool,
) {
    // 立即按给定状态刷新，不重新读内核状态
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let (config, mihomo, _) = load_config(&app);
    let status = app_config::calculate_tray_icon_status(sys_proxy_enabled, tun_enabled);
    // m7-02：tooltip 也要用传入的 sysproxy/tun 状态刷新，与 TS updateTrayToolTip 一致。
    let tooltip = |custom: bool| {
        build_tooltip_with_state(
            &config,
            mihomo.mode(),
            sys_proxy_enabled,
            tun_enabled,
            custom,
        )
    };

    if let Some(source) = custom_icon_for_status(&config, status)
        && let Some(img) = load_custom_icon(&source)
    {
        let _ = tray.set_icon(Some(img));
        let _ = tray.set_tooltip(Some(tooltip(true)));
        return;
    }

    // macOS 流量图标开启时由 trayIconUpdate 负责
    #[cfg(target_os = "macos")]
    {
        if mac_traffic_icon_enabled() {
            let _ = tray.set_tooltip(Some(tooltip(false)));
            return;
        }
    }

    let final_status = if config.disable_tray_icon_color() {
        TrayIconStatus::White
    } else {
        status
    };
    set_status_icon(&tray, final_status);
    let _ = tray.set_tooltip(Some(tooltip(false)));
}

/// 前端 `bridge.send('trayIconUpdate', png, enabled)` 路由过来的命令。
#[tauri::command]
pub fn tray_traffic_icon<R: Runtime>(app: AppHandle<R>, png: String, enabled: bool) {
    set_mac_traffic_icon(enabled);
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let (config, _, _) = load_config(&app);
    let status = current_status(&app);
    if enabled {
        if let Some(source) = custom_icon_for_status(&config, status)
            && let Some(img) = load_custom_icon(&source)
        {
            let _ = tray.set_icon(Some(img));
            return;
        }
        // 前端给的 data URL
        if let Some(img) = load_custom_icon(&png) {
            #[cfg(target_os = "macos")]
            {
                let _ = tray.set_icon_with_as_template(Some(img), true);
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = tray.set_icon(Some(img));
            }
        }
    } else {
        refresh_tray_icon(&app);
    }
}

/// 复制环境变量（`copyEnv` channel）。
#[tauri::command]
pub fn copy_env<R: Runtime>(app: AppHandle<R>, env_type: String) -> Result<(), String> {
    let (config, mihomo, _) = load_config(&app);
    let host = config
        .sys_proxy
        .host
        .clone()
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let proxy_url = format!("http://{host}:{}", mihomo.mixed_port());
    let text = env_text(&env_type, &proxy_url);
    if text.is_empty() {
        return Err(format!("unknown env type: {env_type:?}"));
    }
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_icons_differ_and_only_idle_is_template() {
        // 开代理 / TUN 后图标必须变化（之前 macOS 一律用模板图，开了代理看不出来）
        let idle = icon_bytes(TrayIconStatus::White);
        for s in [
            TrayIconStatus::Blue,
            TrayIconStatus::Green,
            TrayIconStatus::Red,
        ] {
            assert_ne!(icon_bytes(s), idle, "{s:?} 应与未开代理的图标不同");
            assert!(!icon_is_template(s), "{s:?} 彩色图不能当模板图");
            assert!(image_from_bytes(icon_bytes(s)).is_some());
        }
        assert_eq!(
            icon_is_template(TrayIconStatus::White),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn formats_env_text_like_tray_ts() {
        let url = "http://127.0.0.1:7890";
        assert_eq!(
            env_text("bash", url),
            "export https_proxy=http://127.0.0.1:7890 http_proxy=http://127.0.0.1:7890 all_proxy=http://127.0.0.1:7890"
        );
        assert_eq!(
            env_text("cmd", url),
            "set http_proxy=http://127.0.0.1:7890\r\nset https_proxy=http://127.0.0.1:7890"
        );
        assert_eq!(
            env_text("powershell", url),
            "$env:HTTP_PROXY=\"http://127.0.0.1:7890\"; $env:HTTPS_PROXY=\"http://127.0.0.1:7890\""
        );
        assert_eq!(
            env_text("fish", url),
            "set -x http_proxy http://127.0.0.1:7890; set -x https_proxy http://127.0.0.1:7890; set -x all_proxy http://127.0.0.1:7890"
        );
        assert_eq!(
            env_text("nushell", url),
            "$env.HTTP_PROXY = \"http://127.0.0.1:7890\"; $env.HTTPS_PROXY = \"http://127.0.0.1:7890\"; $env.ALL_PROXY = \"http://127.0.0.1:7890\""
        );
        assert_eq!(env_text("unknown", url), "");
    }

    #[test]
    fn picks_custom_icon_with_fallback() {
        let cfg = AppConfig {
            custom_tray_icons: app_config::CustomTrayIcons {
                off: Some("off.png".into()),
                sys_proxy: Some("sp.png".into()),
                tun: Some("tun.png".into()),
            },
            ..Default::default()
        };
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::White),
            Some("off.png".into())
        );
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::Blue),
            Some("sp.png".into())
        );
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::Green),
            Some("tun.png".into())
        );
        // red 先取 tun，缺失则回退 sysProxy
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::Red),
            Some("tun.png".into())
        );
    }

    #[test]
    fn red_falls_back_to_sysproxy_then_generic() {
        let cfg = AppConfig {
            custom_tray_icons: app_config::CustomTrayIcons {
                sys_proxy: Some("sp.png".into()),
                ..Default::default()
            },
            custom_tray_icon: Some("generic.png".into()),
            ..Default::default()
        };
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::Red),
            Some("sp.png".into())
        );

        let cfg = AppConfig {
            custom_tray_icon: Some("generic.png".into()),
            ..Default::default()
        };
        assert_eq!(
            custom_icon_for_status(&cfg, TrayIconStatus::Red),
            Some("generic.png".into())
        );
    }

    #[test]
    fn mode_label_maps_to_i18n() {
        assert_eq!(mode_label("en-US", "global"), "Global Mode");
        assert_eq!(mode_label("en-US", "direct"), "Direct Mode");
        assert_eq!(mode_label("en-US", "rule"), "Rule Mode");
        assert_eq!(mode_label("en-US", "other"), "Rule Mode");
    }

    #[test]
    fn tooltip_reflects_passed_sysproxy_tun_state() {
        // m7-02：immediate 刷新使用传入的布尔值构造 tooltip，而不是读配置/内核。
        let cfg = AppConfig {
            language: Some("en-US".into()),
            sys_proxy: app_config::SysProxyConfig {
                enable: false,
                ..Default::default()
            },
            ..Default::default()
        };
        // 用传入的 sysproxy=true/tun=false 覆盖配置里的 sysproxy=false
        let tip = build_tooltip_with_state(&cfg, "rule", true, false, false);
        assert!(tip.contains("System Proxy: On"), "{tip}");
        assert!(tip.contains("TUN: Off"), "{tip}");

        let tip = build_tooltip_with_state(&cfg, "rule", false, true, false);
        assert!(tip.contains("System Proxy: Off"), "{tip}");
        assert!(tip.contains("TUN: On"), "{tip}");
    }
}

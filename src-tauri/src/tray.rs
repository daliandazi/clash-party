//! 托盘、菜单与图标的迁移（阶段 3a）。
//!
//! 菜单结构与 `src/main/resolve/tray.ts` 的 `buildContextMenu` 一致。菜单动作直接调 Rust
//! 实现（配置/内核/权限），只读字段直接读 `config.yaml` / `mihomo.yaml` / `profile.yaml`。

use std::path::Path;

use base64::Engine as _;
use serde_json::{Value, json};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::app_config::{self, AppConfig, TrayIconStatus};
use crate::{events, i18n, paths};

const TRAY_ID: &str = "main-tray";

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

/// 代理组子菜单内节点的标签：`名称   (123ms)` / `名称   (Timeout)` / `名称`.
pub fn proxy_node_label(name: &str, delay: i64) -> String {
    let suffix = if delay == -1 {
        String::new()
    } else if delay == 0 {
        "   (Timeout)".to_string()
    } else {
        format!("   ({delay}ms)")
    };
    format!("{name}{suffix}")
}

/// 代理组顶级标签：`showCurrentProxyInTray` 时显示 `名称 | 当前节点`。
pub fn group_label(name: &str, now: &str, show_current: bool) -> String {
    if show_current {
        format!("{name} | {now}")
    } else {
        name.to_string()
    }
}

// 代理组/节点名来自订阅，可能含任意字符，也可能与固定菜单 id（如 `quit`）同名，
// 所以用前缀 + JSON 编码，保证可逆且不冲突。
fn delay_test_id(group: &str) -> String {
    format!("delay:{}", json!(group))
}

fn parse_delay_test_id(id: &str) -> Option<String> {
    serde_json::from_str(id.strip_prefix("delay:")?).ok()
}

fn proxy_item_id(group: &str, proxy: &str) -> String {
    format!("proxy:{}", json!([group, proxy]))
}

fn parse_proxy_item_id(id: &str) -> Option<(String, String)> {
    let (group, proxy): (String, String) = serde_json::from_str(id.strip_prefix("proxy:")?).ok()?;
    Some((group, proxy))
}

/// 从 proxy 对象的 history 取最后一个 delay（与 tray.ts 一致：无 history 视为 -1）。
pub fn last_delay(proxy: &Value) -> i64 {
    proxy
        .get("history")
        .and_then(|h| h.as_array())
        .and_then(|arr| arr.last())
        .and_then(|last| last.get("delay"))
        .and_then(|d| d.as_i64())
        .unwrap_or(-1)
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
    // 占用 TRAY_ID，这里的菜单/点击监听都不会注册
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        // close_tray_icon 只是隐藏，重新显示即可，避免重复注册监听器
        let _ = tray.set_visible(true);
        refresh_tray_icon(app);
        rebuild_tray_menu(app);
        return Ok(());
    }

    let status = if config.disable_tray_icon_color() {
        TrayIconStatus::White
    } else {
        current_status(app)
    };
    let image = image_from_bytes(icon_bytes(status)).ok_or("tray icon load failed")?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .icon(image)
        .show_menu_on_left_click(config.swap_tray_click());

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(icon_is_template(status));
    }

    let tray = builder.build(app)?;

    tray.on_menu_event(|app, event| {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            handle_menu_event(&app, event.id().as_ref()).await;
        });
    });

    // 菜单只在配置/内核事件和菜单动作之后重建。
    // 不能在点击时重建：macOS 弹出菜单期间 set_menu 会把正在显示的菜单换掉，
    // 用户点到的是旧菜单，事件 id 失效，表现为点了没反应。
    tray.on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click {
            button,
            button_state: tauri::tray::MouseButtonState::Up,
            rect,
            ..
        } = event
        {
            let app = tray.app_handle().clone();
            let swap = current_swap_tray_click(&app);
            if matches!(
                (button, swap),
                (MouseButton::Left, false) | (MouseButton::Right, true)
            ) {
                // 托盘弹窗就是整个 app 的界面；托盘事件的矩形是物理像素
                let scale = app
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .map(|m| m.scale_factor())
                    .unwrap_or(1.0);
                crate::popover::toggle(&app, crate::popover::rect_to_px(&rect, scale));
            }
        }
    });

    if cfg!(target_os = "macos") && !config.use_dock_icon() {
        let _ = app.set_dock_visibility(false);
    }

    refresh_tray_icon(app);
    rebuild_tray_menu(app);
    Ok(())
}

fn current_swap_tray_click<R: Runtime>(app: &AppHandle<R>) -> bool {
    if let Ok(dir) = paths::data_dir(app) {
        app_config::read_app_config(&paths::app_config_path(&dir)).swap_tray_click()
    } else {
        false
    }
}

fn current_status<R: Runtime>(app: &AppHandle<R>) -> TrayIconStatus {
    let (cfg, mihomo, _) = load_config(app);
    app_config::calculate_tray_icon_status(cfg.sys_proxy.enable, mihomo.tun_enabled())
}

// ---------------------------------------------------------------------------
// 菜单构建
// ---------------------------------------------------------------------------

async fn fetch_groups<R: Runtime>(app: &AppHandle<R>) -> Vec<Value> {
    match crate::mihomo_api::mihomo_groups(app, false).await {
        Ok(Value::Array(arr)) => arr,
        Ok(other) => {
            log::warn!("mihomoGroups returned non-array: {other}");
            Vec::new()
        }
        Err(e) => {
            log::warn!("mihomoGroups failed: {e}");
            Vec::new()
        }
    }
}

/// 构建托盘菜单（可被悬浮窗 show_context_menu 复用）。返回 None 表示数据不全/失败。
pub async fn build_menu<R: Runtime>(app: &AppHandle<R>) -> Option<Menu<R>> {
    let (config, mihomo, profile) = load_config(app);
    let lang = config.language().to_string();

    // 先取代理分组（唯一 await），避免 `&dyn IsMenuItem` 跨 await 存活破坏 Send。
    let groups = if config.proxy_in_tray() && !cfg!(target_os = "linux") {
        fetch_groups(app).await
    } else {
        Vec::new()
    };

    let floating_visible = app
        .get_webview_window("floating")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);

    let show_window = MenuItem::with_id(
        app,
        "show",
        i18n::t(&lang, "tray.showWindow"),
        true,
        config.show_window_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;
    let show_floating = MenuItem::with_id(
        app,
        "show-floating",
        i18n::t(
            &lang,
            if floating_visible {
                "tray.hideFloatingWindow"
            } else {
                "tray.showFloatingWindow"
            },
        ),
        true,
        config
            .show_floating_window_shortcut
            .as_deref()
            .map(str::to_string),
    )
    .ok()?;

    let separator = || PredefinedMenuItem::separator(app).ok();

    let rule = CheckMenuItem::with_id(
        app,
        "rule",
        i18n::t(&lang, "tray.ruleMode"),
        true,
        mihomo.mode() == "rule",
        config.rule_mode_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;
    let global = CheckMenuItem::with_id(
        app,
        "global",
        i18n::t(&lang, "tray.globalMode"),
        true,
        mihomo.mode() == "global",
        config.global_mode_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;
    let direct = CheckMenuItem::with_id(
        app,
        "direct",
        i18n::t(&lang, "tray.directMode"),
        true,
        mihomo.mode() == "direct",
        config.direct_mode_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;

    let sys_proxy = CheckMenuItem::with_id(
        app,
        "sysproxy",
        i18n::t(&lang, "tray.systemProxy"),
        true,
        config.sys_proxy.enable,
        config
            .trigger_sys_proxy_shortcut
            .as_deref()
            .map(str::to_string),
    )
    .ok()?;
    let tun = CheckMenuItem::with_id(
        app,
        "tun",
        i18n::t(&lang, "tray.tun"),
        true,
        mihomo.tun_enabled(),
        config.trigger_tun_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;

    let menu = Menu::new(app).ok()?;

    let head: Vec<&dyn tauri::menu::IsMenuItem<R>> = vec![&show_window, &show_floating];
    menu.append_items(&head).ok()?;
    if let Some(s) = separator() {
        let _ = menu.append(&s);
    }
    // 规则/全局/直连（单选）
    let modes: Vec<&dyn tauri::menu::IsMenuItem<R>> = vec![&rule, &global, &direct];
    menu.append_items(&modes).ok()?;
    if let Some(s) = separator() {
        let _ = menu.append(&s);
    }
    // 系统代理 / TUN（勾选项）
    let toggles: Vec<&dyn tauri::menu::IsMenuItem<R>> = vec![&sys_proxy, &tun];
    menu.append_items(&toggles).ok()?;

    // 构建代理组子菜单（先构建，稍后按位置插入）
    let group_submenus: Vec<Submenu<R>> = build_group_submenus(app, &config, &groups, &lang);
    log::debug!(
        "tray menu: {} groups fetched, {} submenus built",
        groups.len(),
        group_submenus.len()
    );

    // 代理组
    if !group_submenus.is_empty() {
        if let Some(s) = separator() {
            let _ = menu.append(&s);
        }
        if config.tray_proxy_group_style() == "submenu" {
            let proxy_groups = Submenu::with_id(
                app,
                "proxy-groups",
                i18n::t(&lang, "tray.proxyGroups"),
                true,
            )
            .ok()?;
            let refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = group_submenus
                .iter()
                .map(|g| g as &dyn tauri::menu::IsMenuItem<R>)
                .collect();
            proxy_groups.append_items(&refs).ok()?;
            let _ = menu.append(&proxy_groups);
        } else {
            let refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = group_submenus
                .iter()
                .map(|g| g as &dyn tauri::menu::IsMenuItem<R>)
                .collect();
            menu.append_items(&refs).ok()?;
        }
    }

    if let Some(s) = separator() {
        let _ = menu.append(&s);
    }

    // 订阅配置子菜单
    let profiles = Submenu::with_id(app, "profiles", i18n::t(&lang, "tray.profiles"), true).ok()?;
    let mut profile_items: Vec<CheckMenuItem<R>> = Vec::new();
    for item in &profile.items {
        let id = item.id.clone().unwrap_or_default();
        let name = item.name.clone().unwrap_or_default();
        let checked = Some(&id) == profile.current.as_ref();
        if let Ok(ci) = CheckMenuItem::with_id(
            app,
            format!("profile:{id}"),
            name,
            true,
            checked,
            None::<String>,
        ) {
            profile_items.push(ci);
        }
    }
    let profile_refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = profile_items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<R>)
        .collect();
    profiles.append_items(&profile_refs).ok()?;
    let _ = menu.append(&profiles);

    if let Some(s) = separator() {
        let _ = menu.append(&s);
    }

    // 打开目录子菜单（应用目录 / 工作目录 / 内核目录 / 日志目录）
    let open_dirs = Submenu::with_id(
        app,
        "open-dirs",
        i18n::t(&lang, "tray.openDirectories.title"),
        true,
    )
    .ok()?;
    let dir_entries = [
        ("dir-app", "tray.openDirectories.appDir"),
        ("dir-work", "tray.openDirectories.workDir"),
        ("dir-core", "tray.openDirectories.coreDir"),
        ("dir-log", "tray.openDirectories.logDir"),
    ];
    let mut dir_items: Vec<MenuItem<R>> = Vec::new();
    for (id, label_key) in &dir_entries {
        if let Ok(mi) = MenuItem::with_id(app, *id, i18n::t(&lang, label_key), true, None::<String>)
        {
            dir_items.push(mi);
        }
    }
    let dir_refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = dir_items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<R>)
        .collect();
    open_dirs.append_items(&dir_refs).ok()?;
    let _ = menu.append(&open_dirs);

    // 复制环境变量
    let env_types = config.env_type();
    if env_types.len() > 1 {
        let copy_env_sub =
            Submenu::with_id(app, "copy-env", i18n::t(&lang, "tray.copyEnv"), true).ok()?;
        let mut env_items: Vec<MenuItem<R>> = Vec::new();
        for t in &env_types {
            if let Ok(mi) =
                MenuItem::with_id(app, format!("copyenv:{t}"), t.clone(), true, None::<String>)
            {
                env_items.push(mi);
            }
        }
        let env_refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = env_items
            .iter()
            .map(|i| i as &dyn tauri::menu::IsMenuItem<R>)
            .collect();
        copy_env_sub.append_items(&env_refs).ok()?;
        let _ = menu.append(&copy_env_sub);
    } else if let Some(t) = env_types.first() {
        let copyenv_item = MenuItem::with_id(
            app,
            format!("copyenv:{t}"),
            i18n::t(&lang, "tray.copyEnv"),
            true,
            None::<String>,
        )
        .ok()?;
        let _ = menu.append(&copyenv_item);
    }

    if let Some(s) = separator() {
        let _ = menu.append(&s);
    }

    let light_mode = MenuItem::with_id(
        app,
        "quitWithoutCore",
        i18n::t(&lang, "actions.lightMode.button"),
        true,
        config
            .quit_without_core_shortcut
            .as_deref()
            .map(str::to_string),
    )
    .ok()?;
    let restart = MenuItem::with_id(
        app,
        "restart",
        i18n::t(&lang, "actions.restartApp"),
        true,
        config.restart_app_shortcut.as_deref().map(str::to_string),
    )
    .ok()?;
    let quit = MenuItem::with_id(
        app,
        "quit",
        i18n::t(&lang, "actions.quit.button"),
        true,
        Some("CommandOrControl+Q".to_string()),
    )
    .ok()?;
    let tail: Vec<&dyn tauri::menu::IsMenuItem<R>> = vec![&light_mode, &restart, &quit];
    menu.append_items(&tail).ok()?;

    Some(menu)
}

fn build_group_submenus<R: Runtime>(
    app: &AppHandle<R>,
    config: &AppConfig,
    groups: &[Value],
    lang: &str,
) -> Vec<Submenu<R>> {
    let mut out = Vec::new();
    for group in groups {
        let name = group
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let now = group
            .get("now")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let label = group_label(&name, &now, config.show_current_proxy_in_tray());

        let Some(sub) = Submenu::with_id(app, format!("group:{name}"), label, true).ok() else {
            continue;
        };

        // 延迟测试项
        let delay_test = MenuItem::with_id(
            app,
            delay_test_id(&name),
            i18n::t(lang, "tray.delayTest"),
            true,
            None::<String>,
        )
        .ok();
        let sep = PredefinedMenuItem::separator(app).ok();

        let all = group
            .get("all")
            .and_then(|a| a.as_array())
            .cloned()
            .unwrap_or_default();
        let mut child_items: Vec<CheckMenuItem<R>> = Vec::new();
        for proxy in &all {
            let pname = proxy
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            let delay = last_delay(proxy);
            let plabel = proxy_node_label(&pname, delay);
            let checked = pname == now;
            if let Ok(ci) = CheckMenuItem::with_id(
                app,
                proxy_item_id(&name, &pname),
                plabel,
                true,
                checked,
                None::<String>,
            ) {
                child_items.push(ci);
            }
        }

        // 组装子菜单：延迟测试、分隔线、各节点（存于 testUrl 供延迟测试用时读取）
        let mut refs: Vec<&dyn tauri::menu::IsMenuItem<R>> = Vec::new();
        if let Some(dt) = delay_test.as_ref() {
            refs.push(dt);
        }
        if let Some(s) = sep.as_ref() {
            refs.push(s);
        }
        for c in &child_items {
            refs.push(c);
        }
        if sub.append_items(&refs).is_err() {
            continue;
        }
        out.push(sub);
    }
    out
}

// ---------------------------------------------------------------------------
// 菜单动作
// ---------------------------------------------------------------------------

async fn handle_menu_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    log::debug!("tray menu event: {id}");
    match id {
        "show" => crate::commands::show_main(app),
        "show-floating" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::floating::trigger_floating_window(app).await;
            });
        }
        "rule" | "global" | "direct" => switch_mode(app, id).await,
        "sysproxy" => {
            let (config, _, _) = load_config(app);
            let enable = !config.sys_proxy.enable;
            toggle_sysproxy(app, enable).await;
        }
        "tun" => {
            let (_, mihomo, _) = load_config(app);
            let enable = !mihomo.tun_enabled();
            toggle_tun(app, enable).await;
        }
        "quitWithoutCore" => quit_without_core(app).await,
        "restart" => app.request_restart(),
        "quit" => app.exit(0),
        "dir-app" | "dir-work" | "dir-core" | "dir-log" => open_directory(app, id).await,
        _ => {
            if let Some(rest) = id.strip_prefix("profile:") {
                switch_profile(app, rest).await;
            } else if let Some(t) = id.strip_prefix("copyenv:") {
                copy_env_for_type(app, t).await;
            } else if let Some(group) = parse_delay_test_id(id) {
                delay_test(app, &group).await;
            } else if let Some((group, proxy)) = parse_proxy_item_id(id) {
                switch_proxy(app, &group, &proxy).await;
            }
        }
    }
}

async fn open_directory<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let Ok(data_dir) = paths::data_dir(app) else {
        return;
    };
    let path = match id {
        "dir-app" => data_dir,
        "dir-work" => data_dir.join("work"),
        "dir-core" => paths::core_dir(),
        "dir-log" => paths::log_dir(&data_dir),
        _ => return,
    };
    let _ = app.opener().open_path(path.to_string_lossy(), None::<&str>);
}

async fn switch_mode<R: Runtime>(app: &AppHandle<R>, mode: &str) {
    let _ = crate::config::mihomo::patch_controled_mihomo_config_impl(app, json!({ "mode": mode }))
        .await;
    let _ = crate::mihomo_api::patch_mihomo_config(json!({ "mode": mode })).await;
    events::notify(app, "controledMihomoConfigUpdated");
    events::notify(app, "groupsUpdated");
    rebuild_tray_menu(app);
    refresh_tray_icon(app);
}

async fn toggle_sysproxy<R: Runtime>(app: &AppHandle<R>, enable: bool) {
    // m7-01：与 TS 的 triggerSysProxyChecked 一致，开启前先确认内核在 mixed-port 监听，
    // 失败时如实报错且不改配置，避免系统代理指向死端口导致无声断网。
    if let Err(e) = crate::sysproxy::trigger_sys_proxy_checked_inner(app, enable).await {
        log::warn!("Failed to toggle system proxy: {e}");
        let _ = app.notification().builder().title(e).show();
        rebuild_tray_menu(app);
        refresh_tray_icon(app);
        return;
    }
    let _ =
        crate::config::app::patch_app_config_impl(app, json!({ "sysProxy": { "enable": enable } }))
            .await;
    events::notify(app, "appConfigUpdated");
    // 失败时忽略，菜单和图标仍要刷新
    rebuild_tray_menu(app);
    refresh_tray_icon(app);
}

async fn toggle_tun<R: Runtime>(app: &AppHandle<R>, enable: bool) {
    if enable {
        let has_perms = matches!(
            crate::permissions::check_mihomo_core_permissions(app).await,
            Ok(true)
        );
        if !has_perms {
            if cfg!(windows) {
                // m7-08：与 TS 一致，Windows 上 restart_as_admin 已调度提权重启并 app.exit(0)，
                // 不能再继续 patch 配置（由即将退出的进程写配置会与退出赛跑）。
                let granted = crate::permissions::restart_as_admin(app.clone(), true)
                    .await
                    .is_ok();
                if !granted {
                    rebuild_tray_menu(app);
                    refresh_tray_icon(app);
                }
                return;
            }
            let granted = crate::permissions::request_tun_permissions(app.clone())
                .await
                .is_ok();
            if !granted {
                rebuild_tray_menu(app);
                refresh_tray_icon(app);
                return;
            }
        }
        let _ = crate::config::mihomo::patch_controled_mihomo_config_impl(
            app,
            json!({ "tun": { "enable": true }, "dns": { "enable": true } }),
        )
        .await;
    } else {
        let _ = crate::config::mihomo::patch_controled_mihomo_config_impl(
            app,
            json!({ "tun": { "enable": false } }),
        )
        .await;
    }
    events::notify(app, "controledMihomoConfigUpdated");
    rebuild_tray_menu(app);
    refresh_tray_icon(app);
}

async fn switch_proxy<R: Runtime>(app: &AppHandle<R>, group: &str, proxy: &str) {
    let _ = crate::mihomo_api::mihomo_change_proxy(group, proxy).await;
    let (config, _, _) = load_config(app);
    if config.auto_close_connection() {
        let _ = crate::mihomo_api::mihomo_close_all_connections().await;
    }
}

async fn delay_test<R: Runtime>(app: &AppHandle<R>, group: &str) {
    // tray.ts 传 group.testUrl；从 mihomoGroups 重新取该组的 testUrl。
    let test_url = fetch_groups(app)
        .await
        .iter()
        .find(|g| g.get("name").and_then(|n| n.as_str()) == Some(group))
        .and_then(|g| g.get("testUrl").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_default();
    let _ = crate::mihomo_api::mihomo_group_delay(app, group, Some(test_url)).await;
    events::notify(app, "groupsUpdated");
}

async fn switch_profile<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let (_, _, profile) = load_config(app);
    if Some(id) == profile.current.as_deref() {
        return;
    }
    let _ = crate::config::profile::change_current_profile_impl(app, id.to_string()).await;
    events::notify(app, "profileConfigUpdated");
    rebuild_tray_menu(app);
    refresh_tray_icon(app);
}

async fn quit_without_core<R: Runtime>(app: &AppHandle<R>) {
    // 轻量模式：启动 detached 内核后退出 app（与 Rust 侧 core_manager 一致）
    let app_handle = crate::events::latest_app_handle();
    if let Some(h) = app_handle {
        crate::core_manager::quit_without_core(h).await;
    }
    let _ = app;
}

async fn copy_env_for_type<R: Runtime>(app: &AppHandle<R>, env_type: &str) {
    let (config, mihomo, _) = load_config(app);
    let host = config
        .sys_proxy
        .host
        .clone()
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let proxy_url = format!("http://{host}:{}", mihomo.mixed_port());
    let text = env_text(env_type, &proxy_url);
    if !text.is_empty() {
        let _ = app.clipboard().write_text(text);
    }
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
// 重建 / 弹出菜单（供 3b 悬浮窗复用）
// ---------------------------------------------------------------------------

pub fn rebuild_tray_menu<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match build_menu(&app).await {
            Some(menu) => {
                if let Err(e) = tray.set_menu(Some(menu)) {
                    log::warn!("set tray menu failed: {e}");
                }
            }
            None => log::warn!("build tray menu failed"),
        }
    });
}

/// 在指定窗口上弹出托盘同款菜单（`window.popup_menu`）。
pub fn popup<R: Runtime>(app: &AppHandle<R>, window: &tauri::WebviewWindow<R>) {
    let app = app.clone();
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(menu) = build_menu(&app).await {
            let _ = window.popup_menu(&menu);
        }
    });
}

// ---------------------------------------------------------------------------
// 前端路由过来的 channel 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn show_tray_icon<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    // 前端先 patchAppConfig({disableTray:false}) 再调这里；setup_tray 会创建或重新显示
    setup_tray(&app).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn close_tray_icon<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_visible(false).map_err(|e| e.to_string())?;
    }
    Ok(())
}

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

#[tauri::command]
pub fn update_tray_menu<R: Runtime>(app: AppHandle<R>) {
    rebuild_tray_menu(&app);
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
    fn menu_ids_round_trip_names_with_special_characters() {
        for (g, p) in [
            ("G", "N"),
            ("a:b", "c:d"),
            ("quit", "show"),
            ("组 🇭🇰", "\"x\""),
        ] {
            assert_eq!(
                parse_proxy_item_id(&proxy_item_id(g, p)),
                Some((g.into(), p.into()))
            );
            assert_eq!(parse_delay_test_id(&delay_test_id(g)), Some(g.into()));
        }
        // 固定菜单 id 不会被误解析成节点/测速
        for fixed in ["quit", "show", "rule", "profile:x", "copyenv:bash"] {
            assert_eq!(parse_proxy_item_id(fixed), None);
            assert_eq!(parse_delay_test_id(fixed), None);
        }
    }

    #[test]
    fn formats_proxy_node_labels() {
        assert_eq!(proxy_node_label("Node A", 123), "Node A   (123ms)");
        assert_eq!(proxy_node_label("Node A", 0), "Node A   (Timeout)");
        assert_eq!(proxy_node_label("Node A", -1), "Node A");
    }

    #[test]
    fn formats_group_labels() {
        assert_eq!(group_label("G", "n1", false), "G");
        assert_eq!(group_label("G", "n1", true), "G | n1");
    }

    #[test]
    fn reads_last_delay_from_history() {
        let proxy = json!({ "history": [{ "delay": 10 }, { "delay": 0 }] });
        assert_eq!(last_delay(&proxy), 0);
        let no_history = json!({ "name": "x" });
        assert_eq!(last_delay(&no_history), -1);
        let empty = json!({ "history": [] });
        assert_eq!(last_delay(&empty), -1);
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

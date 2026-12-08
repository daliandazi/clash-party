//! 只读配置读取：托盘 / 快捷键 / 悬浮窗用到的字段。
//!
//! 数据目录内 `config.yaml`、`mihomo.yaml`、`profile.yaml` 由 node-backend 同步写盘，
//! 因此 Rust 直接读文件拿到的是最新值。任何字段缺失或整份读失败时退回默认值，
//! 与 `src/main/utils/template.ts` 保持一致。

use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrayIconStatus {
    #[default]
    White,
    Blue,
    Green,
    Red,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SysProxyConfig {
    pub enable: bool,
    pub host: Option<String>,
    pub mode: Option<String>,
    pub bypass: Option<Vec<String>>,
    pub pac_script: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomTrayIcons {
    pub off: Option<String>,
    pub sys_proxy: Option<String>,
    pub tun: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppConfig {
    pub language: Option<String>,
    pub sys_proxy: SysProxyConfig,
    pub env_type: Option<Vec<String>>,
    pub auto_close_connection: Option<bool>,
    pub proxy_in_tray: Option<bool>,
    pub show_current_proxy_in_tray: Option<bool>,
    pub tray_proxy_group_style: Option<String>,
    pub swap_tray_click: Option<bool>,
    pub disable_tray_icon_color: Option<bool>,
    pub disable_tray: Option<bool>,
    pub use_dock_icon: Option<bool>,
    pub show_floating_window: Option<bool>,
    pub enable_traffic_logger: Option<bool>,
    pub custom_tray_icon: Option<String>,
    pub custom_tray_icons: CustomTrayIcons,
    pub show_window_shortcut: Option<String>,
    pub show_floating_window_shortcut: Option<String>,
    pub trigger_sys_proxy_shortcut: Option<String>,
    pub trigger_tun_shortcut: Option<String>,
    pub rule_mode_shortcut: Option<String>,
    pub global_mode_shortcut: Option<String>,
    pub direct_mode_shortcut: Option<String>,
    pub restart_app_shortcut: Option<String>,
    pub quit_without_core_shortcut: Option<String>,
    pub copy_env_shortcut: Option<String>,
}

impl AppConfig {
    pub fn language(&self) -> &str {
        self.language.as_deref().unwrap_or("zh-CN")
    }

    /// system proxy 模式：`auto`（PAC）或 `manual`，默认 `manual`（与 sysproxy.ts 一致）。
    pub fn sys_proxy_mode(&self) -> &str {
        match self.sys_proxy.mode.as_deref() {
            Some("auto") => "auto",
            _ => "manual",
        }
    }

    pub fn env_type(&self) -> Vec<String> {
        self.env_type.clone().unwrap_or_else(|| {
            if cfg!(windows) {
                vec!["powershell".to_string()]
            } else {
                vec!["bash".to_string()]
            }
        })
    }

    pub fn auto_close_connection(&self) -> bool {
        self.auto_close_connection.unwrap_or(true)
    }

    pub fn proxy_in_tray(&self) -> bool {
        self.proxy_in_tray.unwrap_or(true)
    }

    pub fn show_current_proxy_in_tray(&self) -> bool {
        self.show_current_proxy_in_tray.unwrap_or(false)
    }

    pub fn tray_proxy_group_style(&self) -> &str {
        self.tray_proxy_group_style.as_deref().unwrap_or("default")
    }

    pub fn swap_tray_click(&self) -> bool {
        self.swap_tray_click.unwrap_or(false)
    }

    pub fn disable_tray_icon_color(&self) -> bool {
        self.disable_tray_icon_color.unwrap_or(false)
    }

    pub fn disable_tray(&self) -> bool {
        self.disable_tray.unwrap_or(false)
    }

    pub fn use_dock_icon(&self) -> bool {
        self.use_dock_icon.unwrap_or(true)
    }

    /// 启动时显示悬浮窗会读取。
    /// 流量统计开关，缺省开启（与 template.rs 一致）。
    pub fn enable_traffic_logger(&self) -> bool {
        self.enable_traffic_logger.unwrap_or(true)
    }

    pub fn show_floating_window(&self) -> bool {
        self.show_floating_window.unwrap_or(false)
    }

    pub fn custom_tray_icon(&self) -> Option<&str> {
        self.custom_tray_icon.as_deref().filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MihomoTunConfig {
    pub enable: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MihomoConfig {
    pub mode: String,
    pub tun: MihomoTunConfig,
    pub mixed_port: Option<u16>,
}

impl MihomoConfig {
    pub fn mode(&self) -> &str {
        if self.mode.is_empty() {
            "rule"
        } else {
            &self.mode
        }
    }

    pub fn tun_enabled(&self) -> bool {
        self.tun.enable
    }

    pub fn mixed_port(&self) -> u16 {
        self.mixed_port.unwrap_or(7890)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileItem {
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileConfig {
    pub current: Option<String>,
    pub items: Vec<ProfileItem>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawAppConfig {
    language: Option<String>,
    sys_proxy: RawSysProxy,
    env_type: Option<Vec<String>>,
    auto_close_connection: Option<bool>,
    proxy_in_tray: Option<bool>,
    show_current_proxy_in_tray: Option<bool>,
    tray_proxy_group_style: Option<String>,
    swap_tray_click: Option<bool>,
    disable_tray_icon_color: Option<bool>,
    disable_tray: Option<bool>,
    use_dock_icon: Option<bool>,
    show_floating_window: Option<bool>,
    enable_traffic_logger: Option<bool>,
    custom_tray_icon: Option<String>,
    custom_tray_icons: RawCustomTrayIcons,
    show_window_shortcut: Option<String>,
    show_floating_window_shortcut: Option<String>,
    trigger_sys_proxy_shortcut: Option<String>,
    trigger_tun_shortcut: Option<String>,
    rule_mode_shortcut: Option<String>,
    global_mode_shortcut: Option<String>,
    direct_mode_shortcut: Option<String>,
    restart_app_shortcut: Option<String>,
    quit_without_core_shortcut: Option<String>,
    copy_env_shortcut: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawSysProxy {
    enable: Option<bool>,
    host: Option<String>,
    mode: Option<String>,
    bypass: Option<Vec<String>>,
    pac_script: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawCustomTrayIcons {
    off: Option<String>,
    sys_proxy: Option<String>,
    tun: Option<String>,
}

impl From<RawAppConfig> for AppConfig {
    fn from(raw: RawAppConfig) -> Self {
        AppConfig {
            language: raw.language,
            sys_proxy: SysProxyConfig {
                enable: raw.sys_proxy.enable.unwrap_or(false),
                host: raw.sys_proxy.host,
                mode: raw.sys_proxy.mode,
                bypass: raw.sys_proxy.bypass,
                pac_script: raw.sys_proxy.pac_script,
            },
            env_type: raw.env_type,
            auto_close_connection: raw.auto_close_connection,
            proxy_in_tray: raw.proxy_in_tray,
            show_current_proxy_in_tray: raw.show_current_proxy_in_tray,
            tray_proxy_group_style: raw.tray_proxy_group_style,
            swap_tray_click: raw.swap_tray_click,
            disable_tray_icon_color: raw.disable_tray_icon_color,
            disable_tray: raw.disable_tray,
            use_dock_icon: raw.use_dock_icon,
            show_floating_window: raw.show_floating_window,
            enable_traffic_logger: raw.enable_traffic_logger,
            custom_tray_icon: raw.custom_tray_icon,
            custom_tray_icons: CustomTrayIcons {
                off: raw.custom_tray_icons.off,
                sys_proxy: raw.custom_tray_icons.sys_proxy,
                tun: raw.custom_tray_icons.tun,
            },
            show_window_shortcut: raw.show_window_shortcut,
            show_floating_window_shortcut: raw.show_floating_window_shortcut,
            trigger_sys_proxy_shortcut: raw.trigger_sys_proxy_shortcut,
            trigger_tun_shortcut: raw.trigger_tun_shortcut,
            rule_mode_shortcut: raw.rule_mode_shortcut,
            global_mode_shortcut: raw.global_mode_shortcut,
            direct_mode_shortcut: raw.direct_mode_shortcut,
            restart_app_shortcut: raw.restart_app_shortcut,
            quit_without_core_shortcut: raw.quit_without_core_shortcut,
            copy_env_shortcut: raw.copy_env_shortcut,
        }
    }
}

#[derive(Deserialize, Default)]
struct RawTun {
    enable: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawMihomoConfig {
    mode: Option<String>,
    tun: Option<RawTun>,
    #[serde(rename = "mixed-port")]
    mixed_port: Option<u16>,
}

impl From<RawMihomoConfig> for MihomoConfig {
    fn from(raw: RawMihomoConfig) -> Self {
        MihomoConfig {
            mode: raw.mode.unwrap_or_else(|| "rule".to_string()),
            tun: MihomoTunConfig {
                enable: raw.tun.and_then(|t| t.enable).unwrap_or(false),
            },
            mixed_port: raw.mixed_port,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawProfileConfig {
    current: Option<String>,
    items: Option<Vec<RawProfileItem>>,
}

#[derive(Deserialize, Default)]
struct RawProfileItem {
    id: Option<String>,
    name: Option<String>,
}

impl From<RawProfileConfig> for ProfileConfig {
    fn from(raw: RawProfileConfig) -> Self {
        ProfileConfig {
            current: raw.current,
            items: raw
                .items
                .unwrap_or_default()
                .into_iter()
                .map(|i| ProfileItem {
                    id: i.id,
                    name: i.name,
                })
                .collect(),
        }
    }
}

pub fn read_app_config(config_path: &Path) -> AppConfig {
    std::fs::read_to_string(config_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<RawAppConfig>(&s).ok())
        .map(Into::into)
        .unwrap_or_default()
}

pub fn read_mihomo_config(mihomo_path: &Path) -> MihomoConfig {
    std::fs::read_to_string(mihomo_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<RawMihomoConfig>(&s).ok())
        .map(Into::into)
        .unwrap_or_default()
}

pub fn read_profile_config(profile_path: &Path) -> ProfileConfig {
    std::fs::read_to_string(profile_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<RawProfileConfig>(&s).ok())
        .map(Into::into)
        .unwrap_or_default()
}

/// 与 `src/main/core/mihomoApi.ts` 的 calculateTrayIconStatus 一致。
pub fn calculate_tray_icon_status(sys_proxy_enabled: bool, tun_enabled: bool) -> TrayIconStatus {
    if sys_proxy_enabled && tun_enabled {
        TrayIconStatus::Red
    } else if sys_proxy_enabled {
        TrayIconStatus::Blue
    } else if tun_enabled {
        TrayIconStatus::Green
    } else {
        TrayIconStatus::White
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &std::path::Path, content: &str) {
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn reads_app_config_fields_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.yaml");
        write(&config, "");

        // 缺失时全是默认值
        let cfg = read_app_config(&config);
        assert_eq!(cfg.language(), "zh-CN");
        assert!(!cfg.sys_proxy.enable);
        assert!(cfg.proxy_in_tray());
        assert!(cfg.use_dock_icon());

        write(
            &config,
            "language: en-US\n\
             sysProxy:\n  enable: true\n  host: 127.0.0.1\n  mode: auto\n  bypass: [localhost, 127.0.0.1]\n  pacScript: 'function FindProxyForURL(){}'\n\
             envType: [bash, fish]\n\
             autoCloseConnection: false\n\
             proxyInTray: false\n\
             trayProxyGroupStyle: submenu\n\
             useDockIcon: false\n",
        );
        let cfg = read_app_config(&config);
        assert_eq!(cfg.language(), "en-US");
        assert!(cfg.sys_proxy.enable);
        assert_eq!(cfg.sys_proxy.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(cfg.sys_proxy_mode(), "auto");
        assert_eq!(
            cfg.sys_proxy.bypass.as_deref(),
            Some(&["localhost".to_string(), "127.0.0.1".to_string()][..])
        );
        assert_eq!(
            cfg.sys_proxy.pac_script.as_deref(),
            Some("function FindProxyForURL(){}")
        );
        assert_eq!(cfg.env_type(), vec!["bash", "fish"]);
        assert!(!cfg.auto_close_connection());
        assert!(!cfg.proxy_in_tray());
        assert_eq!(cfg.tray_proxy_group_style(), "submenu");
        assert!(!cfg.use_dock_icon());
    }

    #[test]
    fn sys_proxy_mode_defaults_to_manual() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.sys_proxy_mode(), "manual");
    }

    #[test]
    fn invalid_yaml_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.yaml");
        write(&config, ": not yaml [");
        let cfg = read_app_config(&config);
        assert_eq!(cfg.language(), "zh-CN");
        assert!(cfg.use_dock_icon());
    }

    #[test]
    fn reads_mihomo_config_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mihomo = dir.path().join("mihomo.yaml");
        let cfg = read_mihomo_config(&mihomo);
        assert_eq!(cfg.mode(), "rule");
        assert!(!cfg.tun_enabled());
        assert_eq!(cfg.mixed_port(), 7890);

        write(
            &mihomo,
            "mode: global\ntun:\n  enable: true\nmixed-port: 9999\n",
        );
        let cfg = read_mihomo_config(&mihomo);
        assert_eq!(cfg.mode(), "global");
        assert!(cfg.tun_enabled());
        assert_eq!(cfg.mixed_port(), 9999);
    }

    #[test]
    fn reads_profile_config() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile.yaml");
        write(
            &profile,
            "current: abc\nitems:\n  - id: abc\n    name: My Profile\n",
        );
        let cfg = read_profile_config(&profile);
        assert_eq!(cfg.current.as_deref(), Some("abc"));
        assert_eq!(cfg.items.len(), 1);
        assert_eq!(cfg.items[0].id.as_deref(), Some("abc"));
        assert_eq!(cfg.items[0].name.as_deref(), Some("My Profile"));
    }

    #[test]
    fn calculates_icon_status() {
        assert_eq!(
            calculate_tray_icon_status(false, false),
            TrayIconStatus::White
        );
        assert_eq!(
            calculate_tray_icon_status(true, false),
            TrayIconStatus::Blue
        );
        assert_eq!(
            calculate_tray_icon_status(false, true),
            TrayIconStatus::Green
        );
        assert_eq!(calculate_tray_icon_status(true, true), TrayIconStatus::Red);
    }
}

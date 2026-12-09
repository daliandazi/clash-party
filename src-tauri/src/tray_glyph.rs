//! 菜单栏托盘图标：黑白猫头鹰剪影，按状态换表情（源文件 `scripts/tray-icons/`，生成到 `icons/tray/`）。
//!
//! - 已连接（系统代理）：斗鸡眼 + 绿点
//! - 未连接：半透明灰、半眯眼叼雪茄
//! - 虚拟网卡（TUN）：墨镜 + 蓝点
//! - 出错（内核没在跑 / 健康检查判定内核卡住或断网）：红色 X 眼
//!
//! 图里带颜色（绿点、红眼、雪茄头），所以不能当模板图交给系统染色；
//! 改为浅色 / 深色菜单栏各一套，由 `menu_bar_is_dark` 选。

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayState {
    On,
    Off,
    Tun,
    Error,
}

macro_rules! glyph {
    ($name:literal) => {
        (
            include_bytes!(concat!("../icons/tray/", $name, "-light.png")).as_slice(),
            include_bytes!(concat!("../icons/tray/", $name, "-dark.png")).as_slice(),
        )
    };
}

const ON: (&[u8], &[u8]) = glyph!("on");
const OFF: (&[u8], &[u8]) = glyph!("off");
const TUN: (&[u8], &[u8]) = glyph!("tun");
const ERROR: (&[u8], &[u8]) = glyph!("error");

/// 状态对应的 PNG。`dark` = 深色菜单栏（白色图形）。
pub fn bytes(state: TrayState, dark: bool) -> &'static [u8] {
    let (light, dark_png) = match state {
        TrayState::On => ON,
        TrayState::Off => OFF,
        TrayState::Tun => TUN,
        TrayState::Error => ERROR,
    };
    if dark { dark_png } else { light }
}

/// 由系统代理 / TUN 开关和是否出错得出状态。出错优先，其次 TUN，再次系统代理。
pub fn state_for(sys_proxy: bool, tun: bool, error: bool) -> TrayState {
    if error {
        TrayState::Error
    } else if tun {
        TrayState::Tun
    } else if sys_proxy {
        TrayState::On
    } else {
        TrayState::Off
    }
}

/// 健康检查写入：内核卡住 / 网络断了时为 true，恢复后置回 false。
static CORE_ERROR: AtomicBool = AtomicBool::new(false);

pub fn set_core_error(error: bool) -> bool {
    CORE_ERROR.swap(error, Ordering::Relaxed) != error
}

pub fn core_error() -> bool {
    CORE_ERROR.load(Ordering::Relaxed)
}

/// 菜单栏当前是不是深色（看托盘按钮自己的外观，跟随壁纸着色 / 系统深色模式）。必须在主线程调用。
///
/// 菜单栏外观是 `NSAppearanceNameVibrantDark` / `VibrantLight`（不是 Aqua / DarkAqua 那一族，
/// 用 bestMatchFromAppearancesWithNames 匹配 Aqua 系会一律落到浅色），所以直接看名字里有没有 Dark。
/// 按钮刚创建、还没显示到菜单栏时外观是默认浅色，要显示后再读（见 tray::setup_tray 的延迟刷新）。
#[cfg(target_os = "macos")]
pub fn menu_bar_is_dark(item: &objc2_app_kit::NSStatusItem) -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSAppearanceCustomization;
    let Some(mtm) = MainThreadMarker::new() else {
        return true;
    };
    let Some(button) = item.button(mtm) else {
        return true;
    };
    is_dark_appearance_name(&button.effectiveAppearance().name().to_string())
}

/// 外观名是不是深色：`NSAppearanceNameDarkAqua` / `NSAppearanceNameVibrantDark` /
/// `NSAppearanceNameAccessibilityHighContrastVibrantDark` 等都含 Dark。
pub fn is_dark_appearance_name(name: &str) -> bool {
    name.contains("Dark")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_glyphs_decode_and_differ() {
        let states = [
            TrayState::On,
            TrayState::Off,
            TrayState::Tun,
            TrayState::Error,
        ];
        for s in states {
            for dark in [false, true] {
                let img = tauri::image::Image::from_bytes(bytes(s, dark)).expect("decode");
                assert_eq!((img.width(), img.height()), (36, 36), "{s:?} {dark}");
            }
            assert_ne!(bytes(s, false), bytes(s, true), "{s:?} 深浅两套应不同");
        }
        assert_ne!(bytes(TrayState::On, false), bytes(TrayState::Off, false));
    }

    #[test]
    fn appearance_names() {
        assert!(is_dark_appearance_name("NSAppearanceNameVibrantDark"));
        assert!(is_dark_appearance_name("NSAppearanceNameDarkAqua"));
        assert!(is_dark_appearance_name(
            "NSAppearanceNameAccessibilityHighContrastVibrantDark"
        ));
        assert!(!is_dark_appearance_name("NSAppearanceNameVibrantLight"));
        assert!(!is_dark_appearance_name("NSAppearanceNameAqua"));
    }

    #[test]
    fn state_priority() {
        assert_eq!(state_for(false, false, false), TrayState::Off);
        assert_eq!(state_for(true, false, false), TrayState::On);
        assert_eq!(state_for(true, true, false), TrayState::Tun);
        assert_eq!(state_for(false, true, false), TrayState::Tun);
        assert_eq!(state_for(true, true, true), TrayState::Error);
        assert_eq!(state_for(false, false, true), TrayState::Error);
    }
}

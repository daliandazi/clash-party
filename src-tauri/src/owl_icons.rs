//! 猫头鹰图标：12 个内置图标（酷 6 个、傻 6 个），可在设置里切换。
//!
//! 每个图标两份图：256px 的圆角大图（Dock、选择页预览）和 44px 的托盘图（菜单栏 22pt@2x）。
//! 全部 `include_bytes!` 进二进制，不依赖打包资源目录。
//! App 本体（访达 / 启动台）的图标在打包时固定为默认的 `silly-1`，运行时不改 `.app`（会破坏签名）。

use serde::Serialize;

/// 未配置或配置了不存在的 id 时用的图标。
pub const DEFAULT_ICON_ID: &str = "silly-1";

pub struct OwlIcon {
    pub id: &'static str,
    /// `cool` / `silly`
    pub group: &'static str,
    pub name: &'static str,
    pub large: &'static [u8],
    pub tray: &'static [u8],
}

macro_rules! owl {
    ($id:literal, $group:literal, $name:literal) => {
        OwlIcon {
            id: $id,
            group: $group,
            name: $name,
            large: include_bytes!(concat!("../icons/owls/", $id, ".png")),
            tray: include_bytes!(concat!("../icons/owls/", $id, "-tray.png")),
        }
    };
}

pub static OWL_ICONS: [OwlIcon; 12] = [
    owl!("silly-1", "silly", "斗鸡眼"),
    owl!("silly-2", "silly", "大小眼"),
    owl!("silly-3", "silly", "震惊"),
    owl!("silly-4", "silly", "歪头"),
    owl!("silly-5", "silly", "睡懵"),
    owl!("silly-6", "silly", "吐舌"),
    owl!("cool-1", "cool", "墨镜"),
    owl!("cool-2", "cool", "飞行镜"),
    owl!("cool-3", "cool", "发光面罩"),
    owl!("cool-4", "cool", "白眼"),
    owl!("cool-5", "cool", "耳机"),
    owl!("cool-6", "cool", "忍者"),
];

/// 按 id 取图标，找不到时回退默认图标。
pub fn resolve(id: Option<&str>) -> &'static OwlIcon {
    let id = id.filter(|s| !s.is_empty()).unwrap_or(DEFAULT_ICON_ID);
    OWL_ICONS
        .iter()
        .find(|i| i.id == id)
        .or_else(|| OWL_ICONS.iter().find(|i| i.id == DEFAULT_ICON_ID))
        .unwrap_or(&OWL_ICONS[0])
}

#[derive(Serialize)]
pub struct OwlIconInfo {
    id: &'static str,
    group: &'static str,
    name: &'static str,
    /// `data:image/png;base64,...`（256px 圆角图）
    image: String,
}

/// 选择页用：全部图标的 id、分组、名字和预览图。
#[tauri::command]
pub fn list_app_icons() -> Vec<OwlIconInfo> {
    use base64::Engine as _;
    OWL_ICONS
        .iter()
        .map(|i| OwlIconInfo {
            id: i.id,
            group: i.group,
            name: i.name,
            image: format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(i.large)
            ),
        })
        .collect()
}

/// 把 Dock 图标换成当前选择的猫头鹰（仅 macOS；Dock 隐藏时设置了也不显示，无害）。
#[cfg(target_os = "macos")]
pub fn apply_dock_icon(icon: &OwlIcon) {
    use objc2::AnyThread as _;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    // 必须在主线程调用 AppKit
    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!("apply_dock_icon called off main thread");
        return;
    };
    let data = NSData::with_bytes(icon.large);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        log::warn!("dock icon decode failed: {}", icon.id);
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

#[cfg(not(target_os = "macos"))]
pub fn apply_dock_icon(_icon: &OwlIcon) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_images_decode() {
        let mut ids: Vec<_> = OWL_ICONS.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), OWL_ICONS.len());
        for i in &OWL_ICONS {
            assert!(tauri::image::Image::from_bytes(i.large).is_ok(), "{}", i.id);
            assert!(tauri::image::Image::from_bytes(i.tray).is_ok(), "{}", i.id);
        }
        assert_eq!(OWL_ICONS.iter().filter(|i| i.group == "cool").count(), 6);
        assert_eq!(OWL_ICONS.iter().filter(|i| i.group == "silly").count(), 6);
    }

    #[test]
    fn resolve_falls_back_to_default() {
        assert_eq!(resolve(None).id, DEFAULT_ICON_ID);
        assert_eq!(resolve(Some("")).id, DEFAULT_ICON_ID);
        assert_eq!(resolve(Some("nope")).id, DEFAULT_ICON_ID);
        assert_eq!(resolve(Some("cool-3")).id, "cool-3");
    }
}

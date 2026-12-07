//! 托盘弹窗：点击菜单栏图标，在图标正下方显示整个 app 的界面（设计稿 docs/design/tray-popover-demo.html）。
//!
//! 窗口在启动时创建并隐藏，点开时只做 show/定位，保证秒开。失焦自动收起。
//! 位置计算和"刚收起又被同一次点击打开"的防抖都是纯函数，便于单测。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const POPOVER: &str = "popover";
/// 逻辑尺寸（pt），与设计稿一致。
pub const WIDTH: f64 = 360.0;
pub const HEIGHT: f64 = 620.0;
/// 弹窗圆角（pt），与设计稿一致。
const CORNER_RADIUS: f64 = 22.0;
/// 弹窗与菜单栏图标之间的间距（pt）。
const GAP: f64 = 6.0;
/// 弹窗与屏幕边缘的最小距离（pt）。
const EDGE: f64 = 8.0;
/// 失焦收起后这段时间内的托盘点击视为"关闭"，不再重新打开。
const REOPEN_GUARD: Duration = Duration::from_millis(300);

static LAST_HIDDEN: Mutex<Option<Instant>> = Mutex::new(None);

/// 物理像素矩形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PxRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 计算弹窗左上角（物理像素）：水平对齐到图标中心，顶部在图标下方 GAP，并限制在显示器工作区内。
///
/// `scale` 是显示器缩放比，用于把逻辑尺寸换算成物理像素。
pub fn popover_origin(icon: PxRect, work_area: PxRect, scale: f64) -> (f64, f64) {
    let w = WIDTH * scale;
    let h = HEIGHT * scale;
    let gap = GAP * scale;
    let edge = EDGE * scale;

    let center = icon.x + icon.w / 2.0;
    let min_x = work_area.x + edge;
    let max_x = (work_area.x + work_area.w - w - edge).max(min_x);
    let x = (center - w / 2.0).clamp(min_x, max_x);

    // 菜单栏在顶部：图标下方；否则（极少见，如 Windows 任务栏在底部）放到图标上方
    let below = icon.y + icon.h + gap;
    // 顶部只留图标间距，不再叠加屏幕边距（工作区顶部紧贴菜单栏）
    let y = if below + h <= work_area.y + work_area.h {
        below.max(work_area.y)
    } else {
        (icon.y - gap - h).max(work_area.y + edge)
    };
    (x.round(), y.round())
}

/// 失焦收起与托盘点击几乎同时发生时（点图标本身会先让弹窗失焦），这次点击不应重新打开。
pub fn should_open(last_hidden: Option<Instant>, now: Instant) -> bool {
    match last_hidden {
        Some(t) => now.saturating_duration_since(t) > REOPEN_GUARD,
        None => true,
    }
}

fn mark_hidden() {
    if let Ok(mut g) = LAST_HIDDEN.lock() {
        *g = Some(Instant::now());
    }
}

fn last_hidden() -> Option<Instant> {
    LAST_HIDDEN.lock().ok().and_then(|g| *g)
}

/// 启动时创建隐藏的弹窗窗口。
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    if app.get_webview_window(POPOVER).is_some() {
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, POPOVER, WebviewUrl::App("popover.html".into()))
        .title("Clash Party")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        // 打开系统阴影，像原生菜单栏弹窗一样有外轮廓。
        // 透明窗口的阴影形状取自已绘制的像素；内容未绘制时算出来的是方形，
        // 所以每次显示后都要 refresh_shadow 让系统按圆角玻璃重算（见 show_at）。
        .shadow(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .visible_on_all_workspaces(true)
        .focused(false)
        .build()?;

    crate::glass::apply_rounded(&window, CORNER_RADIUS);

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Focused(false) = event {
            hide(&handle);
        }
    });
    Ok(())
}

pub fn is_visible<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window(POPOVER)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(POPOVER)
        && w.is_visible().unwrap_or(false)
    {
        let _ = w.hide();
        mark_hidden();
        let _ = app.emit_to(POPOVER, "popoverVisibility", false);
        crate::events::set_window_visible(POPOVER, false);
    }
}

/// 在图标下方显示弹窗。`icon` 为托盘事件给出的图标矩形（物理像素）。
pub fn show_at<R: Runtime>(app: &AppHandle<R>, icon: PxRect) {
    let Some(w) = app.get_webview_window(POPOVER) else {
        return;
    };
    let center_x = icon.x + icon.w / 2.0;
    let center_y = icon.y + icon.h / 2.0;
    let monitor = w
        .monitor_from_point(center_x, center_y)
        .ok()
        .flatten()
        .or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let wa = m.work_area();
        let area = PxRect {
            x: wa.position.x as f64,
            y: wa.position.y as f64,
            w: wa.size.width as f64,
            h: wa.size.height as f64,
        };
        // 菜单栏不在工作区内：工作区顶部就是菜单栏底部，把图标矩形当作贴着工作区顶部
        let (x, y) = popover_origin(icon, area, m.scale_factor());
        let _ = w.set_position(tauri::PhysicalPosition::new(x as i32, y as i32));
    }
    let _ = w.show();
    let _ = w.set_focus();
    refresh_shadow(&w);
    let _ = app.emit_to(POPOVER, "popoverVisibility", true);
    crate::events::set_window_visible(POPOVER, true);
}

/// 让系统按当前已绘制的内容（22pt 圆角玻璃）重算窗口阴影。
/// 显示时立即算一次；WebView 可能还没合成完，120ms 后再补一次。
#[cfg(target_os = "macos")]
fn refresh_shadow<R: Runtime>(w: &tauri::WebviewWindow<R>) {
    fn invalidate<R: Runtime>(w: &tauri::WebviewWindow<R>) {
        let target = w.clone();
        // NSWindow 只能在主线程操作
        let _ = w.run_on_main_thread(move || {
            if let Ok(ptr) = target.ns_window()
                && !ptr.is_null()
            {
                // SAFETY: ns_window 返回本窗口存活中的 NSWindow 指针，且当前在主线程
                let ns_window: &objc2_app_kit::NSWindow = unsafe { &*ptr.cast() };
                ns_window.invalidateShadow();
            }
        });
    }
    invalidate(w);
    let later = w.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        invalidate(&later);
    });
}

#[cfg(not(target_os = "macos"))]
fn refresh_shadow<R: Runtime>(_w: &tauri::WebviewWindow<R>) {}

/// 托盘点击：可见则收起，否则（排除刚失焦收起的情况）打开。
pub fn toggle<R: Runtime>(app: &AppHandle<R>, icon: PxRect) {
    if is_visible(app) {
        hide(app);
        return;
    }
    if should_open(last_hidden(), Instant::now()) {
        show_at(app, icon);
    }
}

/// 把托盘事件的 Rect 转成物理像素矩形。
pub fn rect_to_px(rect: &tauri::Rect, scale: f64) -> PxRect {
    let pos = rect.position.to_physical::<f64>(scale);
    let size = rect.size.to_physical::<f64>(scale);
    PxRect {
        x: pos.x,
        y: pos.y,
        w: size.width,
        h: size.height,
    }
}

#[tauri::command]
pub fn hide_popover<R: Runtime>(app: AppHandle<R>) {
    hide(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALE: f64 = 2.0;
    // 3024×1964 物理像素的 Retina 屏，菜单栏 37pt → 工作区从 74px 开始
    fn screen() -> PxRect {
        PxRect {
            x: 0.0,
            y: 74.0,
            w: 3024.0,
            h: 1964.0 - 74.0,
        }
    }
    fn icon_at(x: f64) -> PxRect {
        PxRect {
            x,
            y: 0.0,
            w: 44.0,
            h: 74.0,
        }
    }

    #[test]
    fn centers_under_icon() {
        let (x, y) = popover_origin(icon_at(1500.0), screen(), SCALE);
        // 图标中心 1522，弹窗宽 720 → 1162
        assert_eq!(x, 1162.0);
        // 图标底部 74 + 间距 12
        assert_eq!(y, 86.0);
    }

    #[test]
    fn clamps_to_right_edge() {
        let (x, _) = popover_origin(icon_at(2970.0), screen(), SCALE);
        // 3024 - 720 - 16
        assert_eq!(x, 2288.0);
    }

    #[test]
    fn clamps_to_left_edge() {
        let (x, _) = popover_origin(icon_at(10.0), screen(), SCALE);
        assert_eq!(x, 16.0);
    }

    #[test]
    fn works_on_secondary_monitor_with_offset() {
        // 副屏在主屏右侧，原点 x=3024，缩放 1
        let area = PxRect {
            x: 3024.0,
            y: 25.0,
            w: 1920.0,
            h: 1055.0,
        };
        let icon = PxRect {
            x: 4800.0,
            y: 0.0,
            w: 22.0,
            h: 25.0,
        };
        let (x, y) = popover_origin(icon, area, 1.0);
        // 图标中心 4811 - 180 = 4631，右边界 3024+1920-360-8 = 4576
        assert_eq!(x, 4576.0);
        assert_eq!(y, 31.0);
    }

    #[test]
    fn opens_above_when_taskbar_at_bottom() {
        // Windows 任务栏在底部：图标在屏幕底部，下方放不下
        let area = PxRect {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1040.0,
        };
        let icon = PxRect {
            x: 1700.0,
            y: 1040.0,
            w: 24.0,
            h: 40.0,
        };
        let (_, y) = popover_origin(icon, area, 1.0);
        assert_eq!(y, 1040.0 - 6.0 - 620.0);
    }

    #[test]
    fn click_right_after_blur_hide_does_not_reopen() {
        let t = Instant::now();
        assert!(should_open(None, t));
        assert!(!should_open(Some(t), t + Duration::from_millis(50)));
        assert!(should_open(Some(t), t + Duration::from_millis(500)));
    }
}

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{Runtime, WebviewWindow};

static GLASS_APPLIED: AtomicBool = AtomicBool::new(false);

// 系统 NSGlassEffectView 铺在 WebView 下面，仅 macOS 26+ 可用；低版本返回错误，保持不透明窗口
#[cfg(target_os = "macos")]
pub fn apply<R: Runtime>(window: &WebviewWindow<R>) {
    use window_vibrancy::{LiquidGlassOptions, apply_liquid_glass};

    match apply_liquid_glass(window, LiquidGlassOptions::default()) {
        Ok(()) => {
            GLASS_APPLIED.store(true, Ordering::Relaxed);
            log::info!("Liquid glass applied to window {}", window.label());
        }
        Err(e) => log::warn!("Liquid glass unavailable: {}", e),
    }
}

/// 带圆角的玻璃（托盘弹窗用，与设计稿的 22pt 圆角一致）。
#[cfg(target_os = "macos")]
pub fn apply_rounded<R: Runtime>(window: &WebviewWindow<R>, radius: f64) {
    use window_vibrancy::{LiquidGlassOptions, apply_liquid_glass};

    match apply_liquid_glass(window, LiquidGlassOptions::default().radius(radius)) {
        Ok(()) => log::info!(
            "Liquid glass (r={radius}) applied to window {}",
            window.label()
        ),
        Err(e) => log::warn!("Liquid glass unavailable: {}", e),
    }
    clip_corners(window, radius);
}

/// 把窗口内容视图和它的父视图（窗口边框视图）都裁成圆角。
/// 玻璃只给自身设了圆角，WebView 和窗口边框视图仍是矩形，会在圆角外露出方框（2026-12-07 截图）。
/// 必须在主线程调用（与 apply_liquid_glass 相同）。
#[cfg(target_os = "macos")]
fn clip_corners<R: Runtime>(window: &WebviewWindow<R>, radius: f64) {
    use objc2_app_kit::NSView;

    fn round(view: &NSView, radius: f64) {
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(radius);
            layer.setMasksToBounds(true);
        }
    }

    let Ok(ptr) = window.ns_view() else {
        return;
    };
    if ptr.is_null() {
        return;
    }
    // SAFETY: ns_view 返回本窗口存活中的内容视图指针，调用方在主线程
    let content: &NSView = unsafe { &*ptr.cast() };
    round(content, radius);
    // SAFETY: superview 只读取视图层级，主线程调用
    if let Some(frame) = unsafe { content.superview() } {
        round(&frame, radius);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn apply<R: Runtime>(_window: &WebviewWindow<R>) {}

#[cfg(not(target_os = "macos"))]
pub fn apply_rounded<R: Runtime>(_window: &WebviewWindow<R>, _radius: f64) {}

#[tauri::command]
pub fn liquid_glass_enabled() -> bool {
    GLASS_APPLIED.load(Ordering::Relaxed)
}

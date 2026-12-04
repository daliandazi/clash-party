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
}

#[cfg(not(target_os = "macos"))]
pub fn apply<R: Runtime>(_window: &WebviewWindow<R>) {}

#[cfg(not(target_os = "macos"))]
pub fn apply_rounded<R: Runtime>(_window: &WebviewWindow<R>, _radius: f64) {}

#[tauri::command]
pub fn liquid_glass_enabled() -> bool {
    GLASS_APPLIED.load(Ordering::Relaxed)
}

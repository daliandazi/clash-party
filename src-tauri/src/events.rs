//! Rust → 前端事件：与 node-backend `broadcastEvent` 同名事件。
//!
//! 前端 `bridge.on/removeListener` 在 Tauri 模式下除了订阅 node WS，还用
//! `window.__TAURI__.event.listen(channel, ...)` 监听同名事件，因此 Rust 直接用
//! `app.emit(channel, ())` 就能送达。payload 固定为空，前端 handler 以 `({}, ...args)` 调用。

use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Runtime};

pub fn notify<R: Runtime, S: AsRef<str>>(app: &AppHandle<R>, channel: S) {
    let _ = app.emit(channel.as_ref(), ());
}

/// 向指定 label 的窗口发事件。
pub fn notify_to<R: Runtime, S: AsRef<str>>(app: &AppHandle<R>, label: &str, channel: S) {
    let _ = app.emit_to(label, channel.as_ref(), ());
}

/// 前端 `send(channel)` 的事件型通道（原经 Node WS 广播给自己和悬浮窗）。
///
/// 前端在 importLocalBackup 等操作后主动 `ipcSend('appConfigUpdated')` 等，触发托盘重建
/// 并广播给所有窗口；这里结合两者：刷新托盘 + 广播事件。
#[tauri::command]
pub fn emit_config_event<R: Runtime>(app: AppHandle<R>, channel: String) {
    if matches!(
        channel.as_str(),
        "appConfigUpdated"
            | "controledMihomoConfigUpdated"
            | "profileConfigUpdated"
            | "groupsUpdated"
    ) {
        crate::tray::rebuild_tray_menu(&app);
        crate::tray::refresh_tray_icon(&app);
    }
    notify(&app, channel);
}

// ---------------------------------------------------------------------------
// 全局 AppHandle（供需要 long-lived AppHandle 的后台任务用，如 mihomo 事件流）
// ---------------------------------------------------------------------------

static APP_HANDLE: std::sync::Mutex<Option<tauri::AppHandle>> = std::sync::Mutex::new(None);

/// 记录全局 AppHandle（在 `lib.rs::run` 的 setup 里调用）。
pub fn set_app_handle(app: &tauri::AppHandle) {
    if let Ok(mut g) = APP_HANDLE.lock() {
        *g = Some(app.clone());
    }
}

/// 取全局 AppHandle；未设置时返回 None。
pub fn latest_app_handle() -> Option<tauri::AppHandle> {
    APP_HANDLE.lock().ok().and_then(|g| g.clone())
}

// ---------------------------------------------------------------------------
// 界面可见性：界面看不见时不往 WebView 推高频数据（流量、连接、日志），避免后台耗电和卡顿
// ---------------------------------------------------------------------------

/// 各窗口可见性的集合（keyed by window label）。任一窗口可见即认为界面可见。
static WINDOW_VISIBLE: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

/// 纯逻辑：往可见集合增减一个窗口后，界面是否可见。
pub fn ui_visible_after_update(
    set: &std::collections::HashSet<String>,
    label: &str,
    visible: bool,
) -> bool {
    let mut next = set.clone();
    if visible {
        next.insert(label.to_string());
    } else {
        next.remove(label);
    }
    !next.is_empty()
}

/// 更新某窗口的可见状态，并返回更新后的全局可见性。
pub fn set_window_visible(label: &str, visible: bool) -> bool {
    let mut guard = match WINDOW_VISIBLE.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    let next = ui_visible_after_update(&guard, label, visible);
    if visible {
        guard.insert(label.to_string());
    } else {
        guard.remove(label);
    }
    next
}

pub fn ui_visible() -> bool {
    WINDOW_VISIBLE.lock().map(|g| !g.is_empty()).unwrap_or(true)
}

// ---------------------------------------------------------------------------
// 流订阅引用计数：connections/logs 只在 UI 订阅时才 emit（traffic/memory 不归此类）
// ---------------------------------------------------------------------------

/// 流订阅入口（用于 connections/logs 的 refcount）。
static CONNECTIONS_SUBSCRIBERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
static LOGS_SUBSCRIBERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 流订阅种类（对应 set_stream_subscription 命令参数）。
pub enum StreamSubscriptionKind {
    Connections,
    Logs,
}

impl StreamSubscriptionKind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "connections" => Some(StreamSubscriptionKind::Connections),
            "logs" => Some(StreamSubscriptionKind::Logs),
            _ => None,
        }
    }
}

fn adjust_subscription(counter: &std::sync::atomic::AtomicUsize, active: bool) -> usize {
    use std::sync::atomic::Ordering;
    if active {
        counter.fetch_add(1, Ordering::SeqCst) + 1
    } else {
        let mut cur = counter.load(Ordering::SeqCst);
        while cur > 0 {
            match counter.compare_exchange(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        counter.load(Ordering::SeqCst)
    }
}

/// `setStreamSubscription`：调整 connections/logs 的订阅引用计数。
#[tauri::command]
pub fn set_stream_subscription(kind: String, active: bool) {
    let Some(kind) = StreamSubscriptionKind::parse(&kind) else {
        return;
    };
    match kind {
        StreamSubscriptionKind::Connections => {
            adjust_subscription(&CONNECTIONS_SUBSCRIBERS, active);
        }
        StreamSubscriptionKind::Logs => {
            adjust_subscription(&LOGS_SUBSCRIBERS, active);
        }
    }
}

/// connections 流是否应 emit：订阅 > 0 且界面可见。
pub fn connections_subscribed() -> bool {
    CONNECTIONS_SUBSCRIBERS.load(std::sync::atomic::Ordering::SeqCst) > 0 && ui_visible()
}

/// logs 流是否应 emit：订阅 > 0 且界面可见。
pub fn logs_subscribed() -> bool {
    LOGS_SUBSCRIBERS.load(std::sync::atomic::Ordering::SeqCst) > 0 && ui_visible()
}

#[cfg(test)]
mod visibility_tests {
    use super::*;

    #[test]
    fn any_visible_window_keeps_ui_visible() {
        let mut set = std::collections::HashSet::new();
        let r = ui_visible_after_update(&set, "main", true);
        assert!(r);
        set.insert("main".to_string());

        // popover 也显示 → 仍可见
        let r2 = ui_visible_after_update(&set, "popover", true);
        assert!(r2);

        // 关掉 main，popover 仍显示 → 仍可见
        let mut set2 = set.clone();
        set2.insert("popover".to_string());
        set2.remove("main");
        assert!(ui_visible_after_update(&set2, "x", false));

        // 全部隐藏 → 不可见
        let empty: std::collections::HashSet<String> = Default::default();
        assert!(!ui_visible_after_update(&empty, "popover", false));
    }

    #[test]
    fn set_window_visible_tracks_by_label() {
        set_window_visible("main", true);
        assert!(ui_visible());
        set_window_visible("popover", true);
        assert!(ui_visible());
        set_window_visible("main", false);
        assert!(ui_visible());
        set_window_visible("popover", false);
        assert!(!ui_visible());
        // 清理测试状态
        set_window_visible("main", false);
        set_window_visible("popover", false);
    }

    #[test]
    fn subscription_refcount_is_saturating() {
        let c = std::sync::atomic::AtomicUsize::new(0);
        assert_eq!(adjust_subscription(&c, true), 1);
        assert_eq!(adjust_subscription(&c, true), 2);
        assert_eq!(adjust_subscription(&c, false), 1);
        assert_eq!(adjust_subscription(&c, false), 0);
        // 过度 unsubscribe 不产生下溢
        assert_eq!(adjust_subscription(&c, false), 0);
    }
}

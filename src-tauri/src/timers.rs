//! 一次性定时器（可取消）：auto_proxy_switch / runtime_health 共用。
//!
//! 回调内部自行决定是否重排（与 TS 的 `setTimeout` + 回调内 `scheduleXxx` 一致）。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::future::BoxFuture;

/// 一次性定时回调（调用后返回一个 `'static` future）。
pub type TimerCallback = Box<dyn FnMut() -> BoxFuture<'static, ()> + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerHandle(pub u64);

static NEXT_TIMER_ID: AtomicU64 = AtomicU64::new(1);
static TIMER_CANCELS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<u64, Arc<tokio::sync::Notify>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// 派发一次性定时器：sleep 后执行回调，可用 `clear_timer` 提前取消。
pub fn spawn_timer(mut cb: TimerCallback, timeout_ms: u64) -> TimerHandle {
    let id = NEXT_TIMER_ID.fetch_add(1, Ordering::SeqCst);
    let notify = Arc::new(tokio::sync::Notify::new());
    if let Ok(mut g) = TIMER_CANCELS.lock() {
        g.insert(id, notify.clone());
    }
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = notify.notified() => return,
            _ = tokio::time::sleep(Duration::from_millis(timeout_ms)) => {}
        }
        cb().await;
        if let Ok(mut g) = TIMER_CANCELS.lock() {
            g.remove(&id);
        }
    });
    TimerHandle(id)
}

/// 取消一个一次性定时器。
pub fn clear_timer(handle: TimerHandle) {
    if let Ok(mut g) = TIMER_CANCELS.lock()
        && let Some(n) = g.remove(&handle.0)
    {
        n.notify_waiters();
    }
}

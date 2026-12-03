//! 订阅定时更新（per remote profile），语义对照 `src/main/core/profileUpdater.ts`（L3 part A）。
//!
//! 每个 remote/plugin profile 可有一套定时器（interval 分钟或 5 段 cron）。profile 下载
//! 走 `config::profile::add_profile_item_impl`（Rust）；plugin vault 相关
//! （`updatePluginProfile` / `auditPluginVault`）也已迁到 Rust。
//! 后台更新完成后发 `profileConfigUpdated`（前端用它刷新订阅列表更新时间/流量）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Runtime};

/// 定时触发的订阅刷新至少间隔 1 分钟。
const MIN_INTERVAL_MS: u64 = 60 * 1000;
/// JS setTimeout/setInterval 的上限（2^31 - 1 毫秒）。
const MAX_TIMER_DELAY_MS: u64 = 2_147_483_647;

/// 与 TS `safeIntervalMs` 一致：分钟 → 毫秒并发散到 [1 分钟, 2^31-1]。
fn safe_interval_ms(minutes: f64) -> u64 {
    let requested_ms = minutes * 60.0 * 1000.0;
    if !requested_ms.is_finite() || requested_ms <= 0.0 {
        return MIN_INTERVAL_MS;
    }
    (requested_ms.max(MIN_INTERVAL_MS as f64) as u64).min(MAX_TIMER_DELAY_MS)
}

/// 与 TS `intervalDelayMs` 一致：非法/非正的 interval 返回 None。TS 用 `Number(interval)`，
/// 因此数字字符串（如 `"30"`）也会被解析为分钟数，这里同样接受数字或可解析为数字的字符串。
fn interval_delay_ms(interval: Option<&Value>) -> Option<u64> {
    let minutes = interval.and_then(parse_interval_minutes)?;
    if !minutes.is_finite() || minutes <= 0.0 {
        return None;
    }
    Some(safe_interval_ms(minutes))
}

/// 对照 TS `Number(interval)`：数字直接用，字符串解析为 f64（空/纯空白按 NaN 处理）。
fn parse_interval_minutes(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<f64>().ok())
}

/// 每套更新器对应一个可取消的定时任务。取消会唤醒正在 sleep 的任务并让它退出。
struct TimerControl {
    cancelled: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
}

impl TimerControl {
    fn new() -> Self {
        TimerControl {
            cancelled: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }
}

// ---------------------------------------------------------------------------
// 全局单例池（对照 TS 的 intervalPool / delayedUpdatePool / updatingProfileIds）
// ---------------------------------------------------------------------------

struct Pools {
    /// id → 定时任务控制句柄（interval 与 cron 共用）。
    intervals: std::collections::HashMap<String, Arc<TimerControl>>,
    /// id → 延迟更新控制句柄（对照 TS 的 delayedUpdatePool，removeProfileUpdater 时可取消）。
    delayed: std::collections::HashMap<String, Arc<TimerControl>>,
    /// 正在后台更新的 profile id（防止同一 profile 并发更新）。
    updating: std::collections::HashSet<String>,
}

/// 锁中毒（某个持锁任务 panic）时继续使用内部数据，定时器状态仍然一致。
fn pools() -> std::sync::MutexGuard<'static, Pools> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

static POOLS: std::sync::LazyLock<std::sync::Mutex<Pools>> = std::sync::LazyLock::new(|| {
    std::sync::Mutex::new(Pools {
        intervals: std::collections::HashMap::new(),
        delayed: std::collections::HashMap::new(),
        updating: std::collections::HashSet::new(),
    })
});

/// 取具体 Wry 类型的 AppHandle（供 spawn 后台任务用，避免泛型 R 的 Send 边界问题）。
fn wry_handle() -> Option<AppHandle> {
    crate::events::latest_app_handle()
}

// ---------------------------------------------------------------------------
// profile 更新执行
// ---------------------------------------------------------------------------

/// `updateProfile`：remote 下载 + 更新，plugin 走 updatePluginProfile。
async fn update_profile(app: AppHandle, id: String) -> Result<(), String> {
    // 防止并发更新（TS 用 updatingProfileIds 去重，若已在更新直接返回）。
    {
        let mut guard = pools();
        if guard.updating.contains(&id) {
            return Ok(());
        }
        guard.updating.insert(id.clone());
    }
    // 用 RAII 保证 finally 删除（对照 TS 的 finally）。
    let result = update_profile_inner(&app, &id).await;
    pools().updating.remove(&id);
    result
}

async fn update_profile_inner(app: &AppHandle, id: &str) -> Result<(), String> {
    let item = crate::config::profile::get_profile_item_impl(app, Some(id.to_string())).await?;
    let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if item_type == "remote" {
        crate::config::profile::add_profile_item_impl(app, item).await?;
        // 后台定时更新完成后主动通知渲染层（#1570）
        crate::events::notify(app, "profileConfigUpdated");
    } else if item_type == "plugin"
        && let Some(plugin_id) = item
            .get("pluginId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
    {
        // L3 part C：插件订阅刷新改由 Rust 直接实现。
        if let Err(e) =
            crate::plugin::index::update_plugin_profile_impl(app, plugin_id, false).await
        {
            log::warn!("[ProfileUpdater] Failed to update plugin {plugin_id}: {e}");
        }
    }
    Ok(())
}

/// `auditPluginProfileVault`：仅 plugin 且带 pluginId 时审计 vault。
async fn audit_plugin_profile_vault<R: Runtime>(app: &AppHandle<R>, item: &Value) {
    if item.get("type").and_then(|v| v.as_str()) != Some("plugin") {
        return;
    }
    let Some(plugin_id) = item
        .get("pluginId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    if let Err(e) = crate::plugin::index::audit_plugin_vault_impl(app, plugin_id).await {
        log::warn!("[ProfileUpdater] Failed to audit plugin vault {plugin_id}: {e}");
    }
}

/// `updateTask`：把 updateProfile 的失败降级为 warn（不向上抛）。
async fn run_update_task(app: AppHandle, item_id: String, log_label: String) {
    if let Err(e) = update_profile(app, item_id).await {
        log::warn!("[ProfileUpdater] Failed to update {log_label}: {e}");
    }
}

/// interval 定时循环：每 `delay` 运行一次，直到被取消。
async fn interval_loop(
    ctrl: Arc<TimerControl>,
    delay: Duration,
    app: AppHandle,
    item_id: String,
    log_label: String,
) {
    loop {
        tokio::select! {
            _ = ctrl.notify.notified() => return,
            _ = tokio::time::sleep(delay) => {}
        }
        if ctrl.cancelled.load(Ordering::Acquire) {
            return;
        }
        run_update_task(app.clone(), item_id.clone(), log_label.clone()).await;
    }
}

/// cron 定时循环：计算下一次触发时间，sleep 到点再运行，直到被取消。
async fn cron_loop(
    ctrl: Arc<TimerControl>,
    schedule: cron::Schedule,
    app: AppHandle,
    item_id: String,
    log_label: String,
) {
    loop {
        let next = schedule.upcoming(chrono::Utc).next();
        let Some(next) = next else {
            return;
        };
        let d = (next - chrono::Utc::now())
            .to_std()
            .unwrap_or(Duration::from_secs(1));
        tokio::select! {
            _ = ctrl.notify.notified() => return,
            _ = tokio::time::sleep(d) => {}
        }
        if ctrl.cancelled.load(Ordering::Acquire) {
            return;
        }
        run_update_task(app.clone(), item_id.clone(), log_label.clone()).await;
    }
}

// ---------------------------------------------------------------------------
// schedule / add / remove
// ---------------------------------------------------------------------------

/// `scheduleProfileUpdate`：按 item 的 autoUpdate/interval 决定是否排定时器。
fn schedule_profile_update(item: Value) {
    let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(item_type, "remote" | "plugin") {
        return;
    }
    if item.get("autoUpdate").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    let Some(interval) = item.get("interval") else {
        return;
    };
    if interval.is_null() || interval == &Value::from(0) || interval == &Value::from(0.0) {
        return;
    }

    let Some(item_id) = item
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
    else {
        return;
    };
    let log_label = format!("profile {item_id}");
    let Some(app_for_task) = wry_handle() else {
        return;
    };

    // interval 数字（分钟）
    if let Some(delay_ms) = interval_delay_ms(Some(interval)) {
        let ctrl = Arc::new(TimerControl::new());
        let ctrl_for_pool = ctrl.clone();
        let ctrl_for_task = ctrl.clone();
        let item_id_for_task = item_id.clone();
        pools().intervals.insert(item_id.clone(), ctrl_for_pool);
        tauri::async_runtime::spawn(async move {
            interval_loop(
                ctrl_for_task,
                Duration::from_millis(delay_ms),
                app_for_task,
                item_id_for_task,
                log_label,
            )
            .await;
        });
        return;
    }

    // interval 字符串（cron），只接受 5 段。
    let Some(cron_expr) = interval.as_str() else {
        return;
    };
    let trimmed = cron_expr.trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed.split_whitespace().count() != 5 {
        return;
    }
    let Ok(schedule) = trimmed.parse::<cron::Schedule>() else {
        return;
    };

    let ctrl = Arc::new(TimerControl::new());
    let ctrl_for_pool = ctrl.clone();
    let ctrl_for_task = ctrl.clone();
    let item_id_for_task = item_id.clone();
    pools().intervals.insert(item_id.clone(), ctrl_for_pool);
    tauri::async_runtime::spawn(async move {
        cron_loop(
            ctrl_for_task,
            schedule,
            app_for_task,
            item_id_for_task,
            log_label,
        )
        .await;
    });
}

/// `scheduleDelayedCurrentUpdate`：延迟 (interval + 10s) 更新当前 profile。
fn schedule_delayed_current_update(item: Value) {
    let Some(delay_ms) = interval_delay_ms(item.get("interval")) else {
        return;
    };
    let Some(item_id) = item
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
    else {
        return;
    };
    let Some(app) = wry_handle() else {
        return;
    };
    let final_delay = (delay_ms + 10_000).min(MAX_TIMER_DELAY_MS);
    let ctrl = Arc::new(TimerControl::new());
    let ctrl_for_pool = ctrl.clone();
    let ctrl_for_task = ctrl.clone();
    pools().delayed.insert(item_id.clone(), ctrl_for_pool);
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = ctrl_for_task.notify.notified() => return,
            _ = tokio::time::sleep(Duration::from_millis(final_delay)) => {}
        }
        if ctrl_for_task.cancelled.load(Ordering::Acquire) {
            return;
        }
        pools().delayed.remove(&item_id);
        if let Err(e) = update_profile(app, item_id).await {
            log::warn!("[ProfileUpdater] Failed to update current profile: {e}");
        }
    });
}

/// `removeProfileUpdater`：取消并清掉 id 对应的定时/延迟任务。
pub fn remove_profile_updater(id: &str) {
    if let Some(ctrl) = pools().intervals.remove(id) {
        ctrl.cancelled.store(true, Ordering::Release);
        ctrl.notify.notify_waiters();
    }
    if let Some(ctrl) = pools().delayed.remove(id) {
        ctrl.cancelled.store(true, Ordering::Release);
        ctrl.notify.notify_waiters();
    }
}

/// `addProfileUpdater`：先移除旧定时器再按 item 重新排。
pub fn add_profile_updater(item: Value) {
    let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
    remove_profile_updater(id);
    schedule_profile_update(item);
}

/// `initProfileUpdater`：启动时排好全部 remote/plugin profile 的定时器，并按需做首次更新。
pub async fn init_profile_updater<R: Runtime>(app: &AppHandle<R>) {
    let app_config = crate::config::app::get_app_config_impl(app, false).await;
    let auto_update_on_start = app_config
        .as_ref()
        .ok()
        .map(|c| {
            c.get("autoUpdateProfileOnStart")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        })
        .unwrap_or(true);

    let profile_config = crate::config::profile::get_profile_config_impl(app, false).await;
    let current = profile_config.as_ref().ok().and_then(|c| {
        c.get("current")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    });
    let items: Vec<Value> = profile_config
        .as_ref()
        .ok()
        .and_then(|c| c.get("items").and_then(|v| v.as_array()).cloned())
        .unwrap_or_default();

    let current_item = crate::config::profile::get_current_profile_item_impl(app)
        .await
        .ok();

    for item in items
        .iter()
        .filter(|i| i.get("id").and_then(|v| v.as_str()) != current.as_deref())
    {
        audit_plugin_profile_vault(app, item).await;

        let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let auto_update = item.get("autoUpdate").and_then(|v| v.as_bool()) == Some(true);
        let has_interval = item.get("interval").is_some_and(|v| !v.is_null());

        if item_type == "remote" && auto_update && has_interval {
            add_profile_updater(item.clone());
            if auto_update_on_start
                && let Err(e) =
                    crate::config::profile::add_profile_item_impl(app, item.clone()).await
            {
                log::warn!(
                    "[ProfileUpdater] Failed to init profile {}: {e}",
                    item.get("name").and_then(|v| v.as_str()).unwrap_or("")
                );
            }
        }
        if item_type == "plugin" && auto_update && has_interval {
            add_profile_updater(item.clone());
        }
    }

    if let Some(current_item) = current_item.as_ref() {
        audit_plugin_profile_vault(app, current_item).await;
    }

    if let Some(current_item) = current_item.as_ref() {
        let item_type = current_item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let auto_update = current_item.get("autoUpdate").and_then(|v| v.as_bool()) == Some(true);
        let has_interval = current_item.get("interval").is_some_and(|v| !v.is_null());
        let current_id = current_item
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        if item_type == "remote" && auto_update && has_interval {
            if let Some(current_id) = current_id.clone() {
                add_profile_updater(current_item.clone());
                if auto_update_on_start
                    && let Err(e) =
                        crate::config::profile::add_profile_item_impl(app, current_item.clone())
                            .await
                {
                    log::warn!("[ProfileUpdater] Failed to init current profile: {e}");
                }
                let latest_current_item =
                    crate::config::profile::get_profile_item_impl(app, Some(current_id))
                        .await
                        .ok()
                        .filter(|v| !v.is_null())
                        .unwrap_or_else(|| current_item.clone());
                schedule_delayed_current_update(latest_current_item);
            }
        } else if item_type == "plugin"
            && auto_update
            && has_interval
            && current_id.as_deref() != Some("default")
        {
            add_profile_updater(current_item.clone());
        }
    }
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

/// `addProfileUpdater` channel。
#[tauri::command]
pub async fn add_profile_updater_cmd(item: Value) -> Result<(), String> {
    add_profile_updater(item);
    Ok(())
}

/// `removeProfileUpdater` channel。
#[tauri::command]
pub async fn remove_profile_updater_cmd(id: String) -> Result<(), String> {
    remove_profile_updater(&id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn safe_interval_ms_matches_ts() {
        assert_eq!(safe_interval_ms(1.0), MIN_INTERVAL_MS);
        assert_eq!(safe_interval_ms(0.0), MIN_INTERVAL_MS);
        assert_eq!(safe_interval_ms(-5.0), MIN_INTERVAL_MS);
        assert_eq!(safe_interval_ms(f64::NAN), MIN_INTERVAL_MS);
        assert_eq!(safe_interval_ms(2.0), 2 * 60 * 1000);
        // 超大但有限的值被夹到 2^31-1
        assert_eq!(safe_interval_ms(1e12), MAX_TIMER_DELAY_MS);
        // 非有限（Infinity）回退到 MIN
        assert_eq!(safe_interval_ms(f64::MAX), MIN_INTERVAL_MS);
    }

    #[test]
    fn interval_delay_ms_rejects_non_positive_and_non_numeric() {
        assert_eq!(interval_delay_ms(Some(&json!(5))), Some(5 * 60_000));
        assert_eq!(interval_delay_ms(Some(&json!(0))), None);
        assert_eq!(interval_delay_ms(Some(&json!(-1))), None);
        assert_eq!(interval_delay_ms(Some(&json!("0"))), None);
        assert_eq!(interval_delay_ms(Some(&json!("invalid cron"))), None);
        assert_eq!(interval_delay_ms(Some(&json!(""))), None);
        assert_eq!(interval_delay_ms(None), None);
    }

    #[test]
    fn interval_delay_ms_parses_numeric_string_like_number_constructor() {
        // 对照 TS `Number(interval)`：数字字符串同样视作分钟数，避免丢定期更新计划。
        assert_eq!(interval_delay_ms(Some(&json!("30"))), Some(30 * 60_000));
        assert_eq!(interval_delay_ms(Some(&json!(" 30 "))), Some(30 * 60_000));
        assert_eq!(
            interval_delay_ms(Some(&json!("5.5"))),
            Some((5.5 * 60_000.0) as u64)
        );
    }

    #[test]
    fn remove_profile_updater_cancels_pending_delayed_update() {
        // 对照 TS 的 delayedUpdatePool：removeProfileUpdater 应取消已排期的延迟更新，
        // 避免已切换/删除的 profile 仍在其延迟窗口结束后被更新。
        let ctrl = Arc::new(TimerControl::new());
        let cancelled_flag = ctrl.cancelled.clone();
        pools().delayed.insert("profile-x".to_string(), ctrl);

        remove_profile_updater("profile-x");

        assert!(!pools().delayed.contains_key("profile-x"));
        assert!(cancelled_flag.load(Ordering::Acquire));
    }
}

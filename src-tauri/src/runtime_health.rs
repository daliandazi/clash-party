//! 运行时健康（resume 恢复 + 诊断日志），语义对照 `src/main/core/runtimeHealth.ts`（L3 part A）。
//!
//! 系统从睡眠唤醒后，先跑一次自动切换 active 检查，必要时强制重启内核。诊断定期记录
//! 自动切换状态 / 内核状态 / 内存。resume 检测用「墙钟跳变」启发式（睡眠期间进程挂起，
//! Instant 停在原地而 SystemTime 向前跳），逐平台近似 `powerMonitor.on('resume')`。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use serde_json::Value;
use tauri::AppHandle;

use crate::auto_proxy_switch::{TimerCallback, TimerHandle};
use crate::timers::{clear_timer, spawn_timer};

const DEFAULT_RESUME_DELAY_MS: u64 = 5000;
const DEFAULT_RESUME_COOLDOWN_MS: u64 = 60_000;
const DEFAULT_DIAGNOSTICS_INTERVAL_SEC: u64 = 300;

/// 自动切换无法恢复的错误（需强制重启内核）。
static RECOVERABLE_AUTO_SWITCH_ERRORS: std::sync::LazyLock<
    std::collections::HashSet<&'static str>,
> = std::sync::LazyLock::new(|| {
    let mut s = std::collections::HashSet::new();
    s.insert("没有可用候选节点");
    s.insert("目标代理组不存在");
    s.insert("未选择目标代理组");
    s
});

/// `clampDiagnosticsInterval`。
fn clamp_diagnostics_interval(value: Option<f64>) -> u64 {
    match value.filter(|v| v.is_finite()) {
        Some(v) => (v.floor().max(30.0)) as u64,
        None => DEFAULT_DIAGNOSTICS_INTERVAL_SEC,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiagnosticsConfig {
    pub enabled: bool,
    pub interval_sec: u64,
    pub log_memory: bool,
    pub log_core_state: bool,
}

/// `normalizeDiagnosticsConfig`。
pub fn normalize_diagnostics_config(value: Option<&Value>) -> DiagnosticsConfig {
    let Some(v) = value.filter(|v| v.is_object()) else {
        return DiagnosticsConfig {
            enabled: true,
            interval_sec: DEFAULT_DIAGNOSTICS_INTERVAL_SEC,
            log_memory: true,
            log_core_state: true,
        };
    };
    DiagnosticsConfig {
        enabled: v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true),
        interval_sec: clamp_diagnostics_interval(v.get("intervalSec").and_then(|x| x.as_f64())),
        log_memory: v.get("logMemory").and_then(|b| b.as_bool()).unwrap_or(true),
        log_core_state: v
            .get("logCoreState")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
    }
}

// ---------------------------------------------------------------------------
// 依赖注入
// ---------------------------------------------------------------------------

pub trait RuntimeHealthDeps: Send + Sync {
    fn run_active_check(&self) -> BoxFuture<'_, Result<Value, String>>;
    fn restart_core(&self, force_stop: bool) -> BoxFuture<'_, Result<(), String>>;
    fn has_core_process(&self) -> BoxFuture<'_, bool>;
    fn get_auto_switch_state(&self) -> BoxFuture<'_, Value>;
    fn record_recovery(&self, action: &'static str) -> BoxFuture<'_, ()>;
    fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>>;
    fn log_info(&self, message: &str, value: Option<Value>);
    fn log_warn(&self, message: &str, value: Option<Value>);
    fn memory_usage(&self) -> Value;
    fn now(&self) -> DateTime<Utc>;
    fn set_timer(&self, cb: TimerCallback, timeout_ms: u64) -> TimerHandle;
    fn clear_timer(&self, handle: TimerHandle);
}

pub struct RuntimeHealthService {
    deps: Arc<dyn RuntimeHealthDeps>,
    resume_delay_ms: u64,
    resume_cooldown_ms: u64,
    diagnostics_timer: tokio::sync::Mutex<Option<TimerHandle>>,
    diagnostics_generation: AtomicU64,
    /// 上次 resume 恢复的时间戳（毫秒），用于冷却窗口。
    last_resume_recovery_ms: tokio::sync::Mutex<i64>,
}

impl RuntimeHealthService {
    pub fn new(
        deps: Arc<dyn RuntimeHealthDeps>,
        resume_delay_ms: u64,
        resume_cooldown_ms: u64,
    ) -> Self {
        RuntimeHealthService {
            deps,
            resume_delay_ms,
            resume_cooldown_ms,
            diagnostics_timer: tokio::sync::Mutex::new(None),
            diagnostics_generation: AtomicU64::new(0),
            last_resume_recovery_ms: tokio::sync::Mutex::new(0),
        }
    }

    async fn cancel_diagnostics_timer(&self) {
        let mut guard = self.diagnostics_timer.lock().await;
        if let Some(h) = guard.take() {
            self.deps.clear_timer(h);
        }
    }

    pub async fn handle_resume(&self) {
        let current_ms = self.deps.now().timestamp_millis();
        {
            let mut last = self.last_resume_recovery_ms.lock().await;
            if current_ms - *last < self.resume_cooldown_ms as i64 {
                self.deps
                    .log_info("Resume recovery skipped during cooldown", None);
                return;
            }
            *last = current_ms;
        }

        self.deps.log_info("Runtime resume detected", None);
        if self.resume_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.resume_delay_ms)).await;
        }

        let recovery_result: Result<(), String> = async {
            let auto_switch_state = self.deps.run_active_check().await?;
            let last_error = auto_switch_state
                .get("lastError")
                .and_then(|e| e.as_str())
                .map(|s| s.to_string());
            let recoverable = last_error
                .as_deref()
                .map(|e| RECOVERABLE_AUTO_SWITCH_ERRORS.contains(e))
                .unwrap_or(false);
            let should_restart = !self.deps.has_core_process().await || recoverable;

            if should_restart {
                self.deps.restart_core(true).await?;
                self.deps.record_recovery("resume-core-restart").await;
                self.deps.log_warn(
                    "Runtime resume recovery restarted core",
                    Some(serde_json::json!({
                        "lastError": last_error,
                        "coreRunning": self.deps.has_core_process().await
                    })),
                );
            } else {
                self.deps.record_recovery("resume-check-ok").await;
                self.deps.log_info(
                    "Runtime resume recovery completed",
                    Some(serde_json::json!({
                        "lastError": last_error,
                        "coreRunning": self.deps.has_core_process().await
                    })),
                );
            }
            Ok(())
        }
        .await;

        if let Err(e) = recovery_result {
            self.deps
                .log_warn("Runtime resume recovery failed", Some(serde_json::json!(e)));
        }
    }

    async fn log_diagnostics_once(&self, config: &DiagnosticsConfig) {
        let auto_switch = self.deps.get_auto_switch_state().await;
        let mut payload = serde_json::Map::new();

        // summarizeAutoSwitchState
        let summary = {
            let consecutive_failure_proxies = auto_switch
                .get("consecutiveFailures")
                .and_then(|f| f.as_object())
                .map(|m| m.len())
                .unwrap_or(0);
            serde_json::json!({
                "running": auto_switch.get("running").and_then(|r| r.as_bool()).unwrap_or(false),
                "paused": auto_switch.get("paused").and_then(|r| r.as_bool()).unwrap_or(false),
                "checkingActive": auto_switch.get("checkingActive").and_then(|r| r.as_bool()).unwrap_or(false),
                "checkingStandby": auto_switch.get("checkingStandby").and_then(|r| r.as_bool()).unwrap_or(false),
                "currentGroup": auto_switch.get("currentGroup").cloned().unwrap_or(Value::Null),
                "currentProxy": auto_switch.get("currentProxy").cloned().unwrap_or(Value::Null),
                "currentRegion": auto_switch.get("currentRegion").cloned().unwrap_or(Value::Null),
                "consecutiveFailureProxies": consecutive_failure_proxies,
                "lastError": auto_switch.get("lastError").cloned().unwrap_or(Value::Null)
            })
        };
        payload.insert("autoSwitch".to_string(), summary);

        if config.log_core_state {
            payload.insert(
                "coreRunning".to_string(),
                serde_json::json!(self.deps.has_core_process().await),
            );
        }
        if config.log_memory {
            payload.insert("memory".to_string(), self.deps.memory_usage());
        }

        self.deps
            .log_info("Runtime diagnostics", Some(Value::Object(payload)));
    }

    fn schedule_diagnostics(self: &Arc<Self>, config: DiagnosticsConfig, generation: u64) {
        let interval_ms = config.interval_sec * 1000;
        let this = self.clone();
        let handle = self.deps.set_timer(
            Box::new(move || {
                let this = this.clone();
                let config = config.clone();
                Box::pin(async move {
                    this.log_diagnostics_once(&config).await;
                    let still_valid = {
                        let guard = this.diagnostics_timer.lock().await;
                        guard.is_some()
                            && generation == this.diagnostics_generation.load(Ordering::Acquire)
                    };
                    if still_valid {
                        this.schedule_diagnostics(config, generation);
                    }
                })
            }),
            interval_ms,
        );
        tauri::async_runtime::spawn({
            let this = self.clone();
            async move {
                let mut g = this.diagnostics_timer.lock().await;
                *g = Some(handle);
            }
        });
    }

    pub async fn start_diagnostics(self: &Arc<Self>) {
        let generation = self.diagnostics_generation.load(Ordering::Acquire) + 1;
        self.diagnostics_generation
            .store(generation, Ordering::Release);
        self.cancel_diagnostics_timer().await;

        let app_config = self.deps.get_app_config().await;
        if generation != self.diagnostics_generation.load(Ordering::Acquire) {
            return;
        }
        let app_config = match app_config {
            Ok(c) => c,
            Err(_) => return,
        };
        let config = normalize_diagnostics_config(app_config.get("runtimeDiagnostics"));
        if !config.enabled {
            return;
        }
        self.schedule_diagnostics(config, generation);
    }

    pub async fn stop_diagnostics(&self) {
        self.diagnostics_generation.fetch_add(1, Ordering::AcqRel);
        self.cancel_diagnostics_timer().await;
    }
}

// ---------------------------------------------------------------------------
// 生产依赖
// ---------------------------------------------------------------------------

struct AppDeps {
    app: AppHandle,
}

impl RuntimeHealthDeps for AppDeps {
    fn run_active_check(&self) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move {
            crate::auto_proxy_switch::service()
                .run_check("active")
                .await
        })
    }
    fn restart_core(&self, force_stop: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(
            async move { crate::core_manager::restart_core(self.app.clone(), force_stop).await },
        )
    }
    fn has_core_process(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move { crate::core_manager::has_core_process() })
    }
    fn get_auto_switch_state(&self) -> BoxFuture<'_, Value> {
        Box::pin(async move { crate::auto_proxy_switch::service().get_state().await })
    }
    fn record_recovery(&self, action: &'static str) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            crate::auto_proxy_switch::service()
                .record_recovery(action, Utc::now())
                .await;
        })
    }
    fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move { crate::config::app::get_app_config_impl(&self.app, false).await })
    }
    fn log_info(&self, message: &str, value: Option<Value>) {
        match value {
            Some(v) => log::info!("{message} {v}"),
            None => log::info!("{message}"),
        }
    }
    fn log_warn(&self, message: &str, value: Option<Value>) {
        match value {
            Some(v) => log::warn!("{message} {v}"),
            None => log::warn!("{message}"),
        }
    }
    fn memory_usage(&self) -> Value {
        process_memory_summary()
    }
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
    fn set_timer(&self, cb: TimerCallback, timeout_ms: u64) -> TimerHandle {
        spawn_timer(cb, timeout_ms)
    }
    fn clear_timer(&self, handle: TimerHandle) {
        clear_timer(handle);
    }
}

/// `process.memoryUsage` 的近似：Linux 读 /proc/self/stat，其它平台返回 rss 为 0。
fn process_memory_summary() -> Value {
    #[cfg(target_os = "linux")]
    {
        if let Ok(stat) = std::fs::read_to_string("/proc/self/statm")
            && let Some(pages) = stat
                .split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u64>().ok())
        {
            let page_size = 4096u64;
            let rss = pages * page_size;
            return serde_json::json!({
                "rss": rss,
                "heapTotal": 0,
                "heapUsed": 0,
                "external": 0,
                "arrayBuffers": 0
            });
        }
    }
    let _ = ();
    serde_json::json!({
        "rss": 0,
        "heapTotal": 0,
        "heapUsed": 0,
        "external": 0,
        "arrayBuffers": 0
    })
}

// ---------------------------------------------------------------------------
// 全局单例 + 启动入口 + resume 检测
// ---------------------------------------------------------------------------

static SERVICE: std::sync::OnceLock<Arc<RuntimeHealthService>> = std::sync::OnceLock::new();

pub(crate) fn service() -> Arc<RuntimeHealthService> {
    SERVICE
        .get_or_init(|| {
            let app = crate::events::latest_app_handle().expect("no app handle for runtime-health");
            Arc::new(RuntimeHealthService::new(
                Arc::new(AppDeps { app }),
                DEFAULT_RESUME_DELAY_MS,
                DEFAULT_RESUME_COOLDOWN_MS,
            ))
        })
        .clone()
}

/// 核心就绪后由 lib.rs 调用（对照 startup.ts 的 startRuntimeDiagnostics）。
pub async fn start_runtime_diagnostics() {
    service().start_diagnostics().await;
}

/// 退出时停止诊断定时器（对照 index.ts 的 stopRuntimeDiagnostics）。
pub async fn stop_runtime_diagnostics() {
    service().stop_diagnostics().await;
}

/// resume 恢复入口（对照 `handleRuntimeResume`）。
pub async fn handle_runtime_resume() {
    service().handle_resume().await;
}

/// 启动 resume 监听（墙钟跳变启发式）。检测到「瞬时墙钟比 Instant 多走了一大段」即视为唤醒。
pub fn start_resume_watcher() {
    tauri::async_runtime::spawn(async {
        let mut last = std::time::Instant::now();
        let mut last_wall = std::time::SystemTime::now();
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let now = std::time::Instant::now();
            let wall = std::time::SystemTime::now();
            let elapsed = now.duration_since(last);
            let wall_elapsed = wall.duration_since(last_wall).unwrap_or_default();
            last = now;
            last_wall = wall;
            // 睡眠期间 Instant 不前进（macOS/Linux/macOS/Windows 的 suspend 语义相同），
            // 墙钟前进了显著多于进程被调度的时间 => 判定为唤醒。
            let gap = wall_elapsed.as_millis().saturating_sub(elapsed.as_millis());
            if gap > 5000 {
                log::info!("Runtime resume detected (clock gap {gap}ms)");
                handle_runtime_resume().await;
            }
        }
    });
}

// ---------------------------------------------------------------------------
// tauri 命令（仅 getRuntimeDiagnostics 相关的 channel 不需要；resume/diagnostics 由内部驱动）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct MockDeps {
        run_active_check: std::sync::Mutex<Result<Value, String>>,
        restart_calls: std::sync::Mutex<Vec<bool>>,
        has_core: std::sync::Mutex<bool>,
        recoveries: std::sync::Mutex<Vec<&'static str>>,
        infos: std::sync::Mutex<Vec<(String, Option<Value>)>>,
        warns: std::sync::Mutex<Vec<(String, Option<Value>)>>,
        app_config: std::sync::Mutex<Value>,
        state: std::sync::Mutex<Value>,
        now_fixed: DateTime<Utc>,
        memory: Value,
        set_timer_calls: std::sync::Mutex<Vec<TimerCallback>>,
    }

    impl RuntimeHealthDeps for MockDeps {
        fn run_active_check(&self) -> BoxFuture<'_, Result<Value, String>> {
            Box::pin(async move { self.run_active_check.lock().unwrap().clone() })
        }
        fn restart_core(&self, force_stop: bool) -> BoxFuture<'_, Result<(), String>> {
            self.restart_calls.lock().unwrap().push(force_stop);
            Box::pin(async move { Ok(()) })
        }
        fn has_core_process(&self) -> BoxFuture<'_, bool> {
            Box::pin(async move { *self.has_core.lock().unwrap() })
        }
        fn get_auto_switch_state(&self) -> BoxFuture<'_, Value> {
            Box::pin(async move { self.state.lock().unwrap().clone() })
        }
        fn record_recovery(&self, action: &'static str) -> BoxFuture<'_, ()> {
            self.recoveries.lock().unwrap().push(action);
            Box::pin(async {})
        }
        fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>> {
            Box::pin(async move { Ok(self.app_config.lock().unwrap().clone()) })
        }
        fn log_info(&self, message: &str, value: Option<Value>) {
            self.infos
                .lock()
                .unwrap()
                .push((message.to_string(), value));
        }
        fn log_warn(&self, message: &str, value: Option<Value>) {
            self.warns
                .lock()
                .unwrap()
                .push((message.to_string(), value));
        }
        fn memory_usage(&self) -> Value {
            self.memory.clone()
        }
        fn now(&self) -> DateTime<Utc> {
            self.now_fixed
        }
        fn set_timer(&self, cb: TimerCallback, _timeout_ms: u64) -> TimerHandle {
            self.set_timer_calls.lock().unwrap().push(cb);
            TimerHandle(1)
        }
        fn clear_timer(&self, _handle: TimerHandle) {}
    }

    fn base_mock() -> MockDeps {
        MockDeps {
            run_active_check: std::sync::Mutex::new(Ok(serde_json::json!({ "lastError": null }))),
            restart_calls: std::sync::Mutex::new(Vec::new()),
            has_core: std::sync::Mutex::new(true),
            recoveries: std::sync::Mutex::new(Vec::new()),
            infos: std::sync::Mutex::new(Vec::new()),
            warns: std::sync::Mutex::new(Vec::new()),
            app_config: std::sync::Mutex::new(serde_json::json!({
                "runtimeDiagnostics": { "enabled": true, "intervalSec": 300, "logMemory": true, "logCoreState": true }
            })),
            state: std::sync::Mutex::new(serde_json::json!({
                "running": true,
                "paused": false,
                "checkingActive": false,
                "checkingStandby": false,
                "consecutiveFailures": {},
                "lastDelays": {},
                "buckets": [],
                "unknownProxies": [],
                "excludedProxies": []
            })),
            now_fixed: DateTime::<Utc>::from_timestamp_millis(1_758_000_000_000).unwrap(),
            memory: serde_json::json!({
                "rss": 100, "heapTotal": 80, "heapUsed": 40, "external": 10, "arrayBuffers": 5
            }),
            set_timer_calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn clamp_interval_matches_ts() {
        assert_eq!(clamp_diagnostics_interval(None), 300);
        assert_eq!(clamp_diagnostics_interval(Some(10.0)), 30);
        assert_eq!(clamp_diagnostics_interval(Some(300.0)), 300);
        assert_eq!(clamp_diagnostics_interval(Some(f64::NAN)), 300);
    }

    #[test]
    fn normalize_config_defaults_enabled() {
        let c = normalize_diagnostics_config(None);
        assert!(c.enabled);
        assert_eq!(c.interval_sec, 300);
        assert!(c.log_memory);
        assert!(c.log_core_state);
    }

    #[tokio::test]
    async fn runs_recovery_after_resume_delay() {
        let deps = Arc::new(base_mock());
        let svc = RuntimeHealthService::new(deps.clone(), 0, 60_000);
        svc.handle_resume().await;
        assert_eq!(
            deps.recoveries.lock().unwrap().as_slice(),
            &["resume-check-ok"]
        );
        assert!(deps.restart_calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn restarts_core_when_resume_cannot_find_usable_proxy() {
        let deps = base_mock();
        *deps.run_active_check.lock().unwrap() =
            Ok(serde_json::json!({ "lastError": "没有可用候选节点" }));
        let deps = Arc::new(deps);
        let svc = RuntimeHealthService::new(deps.clone(), 0, 60_000);
        svc.handle_resume().await;
        assert_eq!(
            deps.recoveries.lock().unwrap().as_slice(),
            &["resume-core-restart"]
        );
        assert_eq!(deps.restart_calls.lock().unwrap().as_slice(), &[true]);
    }

    #[tokio::test]
    async fn skips_repeated_resume_during_cooldown() {
        let deps = Arc::new(base_mock());
        let svc = RuntimeHealthService::new(deps.clone(), 0, 60_000);
        svc.handle_resume().await;
        svc.handle_resume().await;
        assert_eq!(deps.recoveries.lock().unwrap().len(), 1);
        assert!(
            deps.infos
                .lock()
                .unwrap()
                .iter()
                .any(|(m, _)| m == "Resume recovery skipped during cooldown")
        );
    }

    #[tokio::test]
    async fn logs_diagnostics_and_stops() {
        let deps = Arc::new(base_mock());
        let svc = Arc::new(RuntimeHealthService::new(deps.clone(), 5000, 60_000));
        svc.start_diagnostics().await;
        // 手动触发一次调度回调
        let cb = deps.set_timer_calls.lock().unwrap().pop();
        assert!(cb.is_some());
        if let Some(mut cb) = cb {
            cb().await;
        }
        svc.stop_diagnostics().await;
        assert!(
            deps.infos
                .lock()
                .unwrap()
                .iter()
                .any(|(m, _)| m == "Runtime diagnostics")
        );
    }
}

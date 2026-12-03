//! 自动代理切换，语义对照 `src/main/core/autoProxySwitch.ts`（L3 part A）。
//!
//! 后台故障判断：定时给目标代理组当前节点测速，连续失败达到阈值后切换到同区域/下一区域
//! 的低延迟候选节点。支持负载均衡覆写注入。状态通过 `autoProxySwitchUpdated` 事件推给前端。
//! 纯逻辑（配置规范化、区域分类、桶构建、候选选择）拆成独立函数并用单元测试覆盖。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{DateTime, SecondsFormat, Utc};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

// ---------------------------------------------------------------------------
// 常量与默认配置（对照 DEFAULT_AUTO_SWITCH_CONFIG）
// ---------------------------------------------------------------------------

fn default_regions() -> Vec<Region> {
    vec![
        Region {
            id: "us".to_string(),
            name: "美国".to_string(),
            patterns: vec![
                "US".to_string(),
                "美国".to_string(),
                "United States".to_string(),
            ],
            enabled: true,
        },
        Region {
            id: "jp".to_string(),
            name: "日本".to_string(),
            patterns: vec!["JP".to_string(), "日本".to_string(), "Japan".to_string()],
            enabled: true,
        },
        Region {
            id: "sg".to_string(),
            name: "新加坡".to_string(),
            patterns: vec![
                "SG".to_string(),
                "新加坡".to_string(),
                "Singapore".to_string(),
            ],
            enabled: true,
        },
        Region {
            id: "hk".to_string(),
            name: "香港".to_string(),
            patterns: vec![
                "HK".to_string(),
                "香港".to_string(),
                "Hong Kong".to_string(),
            ],
            enabled: true,
        },
    ]
}

const MIN_ACTIVE_INTERVAL_SEC: u64 = 5;
const MIN_STANDBY_INTERVAL_SEC: u64 = 30;
const MIN_SWITCH_COOLDOWN_SEC: u64 = 30;
const MIN_FAILURE_THRESHOLD: u64 = 1;
const MIN_MAX_DELAY_MS: u64 = 1;
const MIN_DELAY_CONCURRENCY: u64 = 1;
const MAX_DELAY_CONCURRENCY: u64 = 20;

pub const LOAD_BALANCE_OVERRIDE_ID: &str = "auto-switch-lb-override";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub id: String,
    pub name: String,
    pub patterns: Vec<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoSwitchConfig {
    pub enabled: bool,
    pub target_group: String,
    pub target_groups: Vec<String>,
    pub load_balance_mode: bool,
    pub load_balance_group_name: String,
    pub active_interval_sec: u64,
    pub standby_interval_sec: u64,
    pub switch_cooldown_sec: u64,
    pub max_delay_ms: u64,
    pub failure_threshold: u64,
    pub close_connections_on_switch: bool,
    pub delay_concurrency: u64,
    pub retry_timeout_once: bool,
    pub exclude_patterns: Vec<String>,
    pub regions: Vec<Region>,
}

impl AutoSwitchConfig {
    fn default() -> Self {
        AutoSwitchConfig {
            enabled: false,
            target_group: String::new(),
            target_groups: Vec::new(),
            load_balance_mode: false,
            load_balance_group_name: "自动切换-负载均衡".to_string(),
            active_interval_sec: 15,
            standby_interval_sec: 300,
            switch_cooldown_sec: 180,
            max_delay_ms: 800,
            failure_threshold: 2,
            close_connections_on_switch: true,
            delay_concurrency: 4,
            retry_timeout_once: true,
            exclude_patterns: Vec::new(),
            regions: default_regions(),
        }
    }
}

/// 与 TS `clampNumber` 一致。
fn clamp_number(value: Option<f64>, fallback: u64, min: u64, max: Option<u64>) -> u64 {
    let Some(v) = value.filter(|v| v.is_finite()) else {
        return fallback;
    };
    let mut c = v.floor().max(min as f64);
    if let Some(max) = max {
        c = c.min(max as f64);
    }
    if c >= 0.0 && c <= u64::MAX as f64 {
        c as u64
    } else {
        fallback
    }
}

fn trim_nonempty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// `normalizeAutoSwitchConfig`：把 partial config 规范化成完整配置。
pub fn normalize_auto_switch_config(value: Option<&Value>) -> AutoSwitchConfig {
    let defaults = AutoSwitchConfig::default();
    let Some(v) = value.filter(|v| v.is_object()) else {
        return defaults;
    };

    let raw_regions: Vec<Value> = match v.get("regions").and_then(|r| r.as_array()) {
        Some(arr) if !arr.is_empty() => arr.clone(),
        _ => defaults
            .regions
            .iter()
            .map(|r| serde_json::to_value(r.clone()).unwrap_or(Value::Null))
            .collect(),
    };
    let regions: Vec<Region> = raw_regions
        .iter()
        .filter(|region| !region.is_null())
        .map(|region| {
            let id = region
                .get("id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let name = region
                .get("name")
                .and_then(|x| x.as_str())
                .or_else(|| region.get("id").and_then(|x| x.as_str()))
                .unwrap_or("")
                .trim()
                .to_string();
            Region {
                enabled: region
                    .get("enabled")
                    .and_then(|e| e.as_bool())
                    .unwrap_or(true),
                patterns: region
                    .get("patterns")
                    .and_then(|p| p.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| p.as_str().map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
                id,
                name,
            }
        })
        .filter(|r| !r.id.is_empty() && !r.name.is_empty())
        .collect();

    AutoSwitchConfig {
        enabled: v.get("enabled").and_then(|b| b.as_bool()) == Some(true),
        target_group: v
            .get("targetGroup")
            .and_then(|s| s.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| defaults.target_group.clone()),
        target_groups: match v.get("targetGroups").and_then(|g| g.as_array()) {
            Some(arr) => arr
                .iter()
                .filter_map(|g| g.as_str().and_then(trim_nonempty))
                .collect(),
            None => defaults.target_groups.clone(),
        },
        load_balance_mode: v.get("loadBalanceMode").and_then(|b| b.as_bool()) == Some(true),
        load_balance_group_name: v
            .get("loadBalanceGroupName")
            .and_then(|s| s.as_str())
            .and_then(trim_nonempty)
            .unwrap_or_else(|| defaults.load_balance_group_name.clone()),
        active_interval_sec: clamp_number(
            v.get("activeIntervalSec").and_then(|x| x.as_f64()),
            defaults.active_interval_sec,
            MIN_ACTIVE_INTERVAL_SEC,
            None,
        ),
        standby_interval_sec: clamp_number(
            v.get("standbyIntervalSec").and_then(|x| x.as_f64()),
            defaults.standby_interval_sec,
            MIN_STANDBY_INTERVAL_SEC,
            None,
        ),
        switch_cooldown_sec: clamp_number(
            v.get("switchCooldownSec").and_then(|x| x.as_f64()),
            defaults.switch_cooldown_sec,
            MIN_SWITCH_COOLDOWN_SEC,
            None,
        ),
        max_delay_ms: clamp_number(
            v.get("maxDelayMs").and_then(|x| x.as_f64()),
            defaults.max_delay_ms,
            MIN_MAX_DELAY_MS,
            None,
        ),
        failure_threshold: clamp_number(
            v.get("failureThreshold").and_then(|x| x.as_f64()),
            defaults.failure_threshold,
            MIN_FAILURE_THRESHOLD,
            None,
        ),
        close_connections_on_switch: v
            .get("closeConnectionsOnSwitch")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        delay_concurrency: clamp_number(
            v.get("delayConcurrency").and_then(|x| x.as_f64()),
            defaults.delay_concurrency,
            MIN_DELAY_CONCURRENCY,
            Some(MAX_DELAY_CONCURRENCY),
        ),
        retry_timeout_once: v
            .get("retryTimeoutOnce")
            .and_then(|b| b.as_bool())
            .unwrap_or(true),
        exclude_patterns: match v.get("excludePatterns").and_then(|g| g.as_array()) {
            Some(arr) => arr
                .iter()
                .filter_map(|g| g.as_str().and_then(trim_nonempty))
                .collect(),
            None => defaults.exclude_patterns.clone(),
        },
        regions: if regions.is_empty() {
            defaults.regions
        } else {
            regions
        },
    }
}

/// 与 JS 正则元字符转义一致（`[.*+?^${}()|[\]\\]`）。
fn escape_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        if matches!(
            c,
            '.' | '*' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// 用 flags 构 Rust regex（映射 i/m/s，u 为默认；其余忽略）。
fn build_regex(source: &str, flags: &str) -> Option<regex::Regex> {
    let mut b = regex::RegexBuilder::new(source);
    b.case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'));
    b.build().ok()
}

/// 编译 pattern（对照 TS `compilePattern`）：`/source/flags` 或转义字面量（默认不区分大小写）。
fn compile_pattern(pattern: &str) -> Option<regex::Regex> {
    if pattern.starts_with('/')
        && let Some(last_slash) = pattern.rfind('/')
        && last_slash > 0
    {
        let source = &pattern[1..last_slash];
        let flags = &pattern[last_slash + 1..];
        return build_regex(source, flags);
    }
    let escaped = escape_literal(pattern);
    build_regex(&escaped, "i")
}

/// `classifyProxyRegion`：按 region 顺序（enabled 优先）匹配 proxy 名称，返回命中的 region。
pub fn classify_proxy_region<'a>(proxy_name: &str, regions: &'a [Region]) -> Option<&'a Region> {
    for region in regions {
        if !region.enabled {
            continue;
        }
        for pattern in &region.patterns {
            if let Some(re) = compile_pattern(pattern)
                && re.is_match(proxy_name)
            {
                return Some(region);
            }
        }
    }
    None
}

fn match_pattern<'a>(value: &str, patterns: &'a [String]) -> Option<&'a str> {
    for pattern in patterns {
        if let Some(re) = compile_pattern(pattern)
            && re.is_match(value)
        {
            return Some(pattern);
        }
    }
    None
}

/// `isDelayUsable`。
pub fn is_delay_usable(delay: Option<f64>, max_delay_ms: u64) -> bool {
    matches!(delay, Some(d) if d > 0.0 && d <= max_delay_ms as f64)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidateProxy {
    pub name: String,
    pub provider: Option<String>,
    pub region_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub id: String,
    pub name: String,
    pub proxies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedProxy {
    pub name: String,
    pub pattern: String,
}

pub struct BucketResult {
    pub candidates: Vec<CandidateProxy>,
    pub buckets: Vec<Bucket>,
    pub unknown_proxies: Vec<String>,
    pub excluded_proxies: Vec<ExcludedProxy>,
}

/// `buildRegionBuckets`。入参为 (name, provider) 列表。
pub fn build_region_buckets(
    proxies: &[(String, Option<String>)],
    regions: &[Region],
    exclude_patterns: &[String],
) -> BucketResult {
    let enabled_regions: Vec<&Region> = regions.iter().filter(|r| r.enabled).collect();
    let mut buckets: Vec<Bucket> = enabled_regions
        .iter()
        .map(|r| Bucket {
            id: r.id.clone(),
            name: r.name.clone(),
            proxies: Vec::new(),
        })
        .collect();

    let mut candidates: Vec<CandidateProxy> = Vec::new();
    let mut unknown_proxies: Vec<String> = Vec::new();
    let mut excluded_proxies: Vec<ExcludedProxy> = Vec::new();

    for (name, provider) in proxies {
        if let Some(pattern) = match_pattern(name, exclude_patterns) {
            excluded_proxies.push(ExcludedProxy {
                name: name.clone(),
                pattern: pattern.to_string(),
            });
            continue;
        }
        let Some(region) = classify_proxy_region(name, regions) else {
            unknown_proxies.push(name.clone());
            continue;
        };
        if let Some(b) = buckets.iter_mut().find(|b| b.id == region.id) {
            b.proxies.push(name.clone());
        }
        candidates.push(CandidateProxy {
            name: name.clone(),
            provider: provider.clone(),
            region_id: Some(region.id.clone()),
        });
    }

    BucketResult {
        candidates,
        buckets,
        unknown_proxies,
        excluded_proxies,
    }
}

/// `chooseBestCandidate`：按 region 顺序（enabled）选该区域内最低延迟的可用候选。
pub fn choose_best_candidate(
    candidates: &[CandidateProxy],
    config: &AutoSwitchConfig,
    delays: &HashMap<String, DelayEntry>,
    current_proxy: Option<&str>,
) -> Option<CandidateProxy> {
    for region in config.regions.iter().filter(|r| r.enabled) {
        let mut region_candidates: Vec<&CandidateProxy> = candidates
            .iter()
            .filter(|c| c.region_id.as_deref() == Some(region.id.as_str()))
            .filter(|c| current_proxy != Some(c.name.as_str()))
            .filter(|c| {
                is_delay_usable(
                    delays.get(&c.name).and_then(|e| e.delay),
                    config.max_delay_ms,
                )
            })
            .collect();
        region_candidates.sort_by(|a, b| {
            let da = delays
                .get(&a.name)
                .and_then(|e| e.delay)
                .unwrap_or(f64::MAX);
            let db = delays
                .get(&b.name)
                .and_then(|e| e.delay)
                .unwrap_or(f64::MAX);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        if let Some(candidate) = region_candidates.into_iter().next() {
            return Some(candidate.clone());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 状态条目
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayEntry {
    pub delay: Option<f64>,
    pub time: String,
    pub alive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl DelayEntry {
    fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// 与 TS `delayEntryFromResult` 一致：缺失/超时/错误时 delay 记为 `0`（而非 null），
/// 否则前端把 null 直接写入 history[].delay，`null.toString()` 会抛错并破坏超时/不可用样式。
fn delay_entry_from_result(result: Option<Value>, max_delay_ms: u64, time: String) -> DelayEntry {
    let delay = result
        .and_then(|r| r.get("delay").and_then(|d| d.as_f64()))
        .unwrap_or(0.0);
    let alive = is_delay_usable(Some(delay), max_delay_ms);
    DelayEntry {
        delay: Some(delay),
        time,
        alive,
        error: None,
    }
}

fn delay_entry_error(err: String, time: String) -> DelayEntry {
    DelayEntry {
        delay: Some(0.0),
        time,
        alive: false,
        error: Some(err),
    }
}

// ---------------------------------------------------------------------------
// 依赖注入（生产走 Rust 配置/mihomo；测试注入 mock 与受控定时器）
// ---------------------------------------------------------------------------

/// 一次性定时回调。回调内部自行决定是否重排（与 TS setTimeout+scheduleXxx 一致）。
pub use crate::timers::TimerCallback;
pub use crate::timers::TimerHandle;

pub trait AutoSwitchDeps: Send + Sync {
    fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>>;
    fn mihomo_groups(&self, include_hidden: bool) -> BoxFuture<'_, Result<Value, String>>;
    fn mihomo_proxy_delay(
        &self,
        proxy: &str,
        url: Option<&str>,
        provider: Option<&str>,
    ) -> BoxFuture<'_, Result<Value, String>>;
    fn mihomo_change_proxy(&self, group: &str, proxy: &str)
    -> BoxFuture<'_, Result<Value, String>>;
    fn mihomo_close_all_connections(&self) -> BoxFuture<'_, Result<Value, String>>;
    fn notify(&self, state: Value);
    fn now(&self) -> DateTime<Utc>;
    fn set_timer(&self, cb: TimerCallback, timeout_ms: u64) -> TimerHandle;
    fn clear_timer(&self, handle: TimerHandle);

    /// 负载均衡覆写注入（生产实现；测试可保持默认 no-op）。
    fn upsert_load_balance_override(
        &self,
        _group_name: String,
        _proxy_names: Vec<String>,
        _test_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn remove_load_balance_override(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn now_iso(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_iso_ms(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc).timestamp_millis())
}

// ---------------------------------------------------------------------------
// 目标组上下文
// ---------------------------------------------------------------------------

struct TargetGroupContext {
    group_name: String,
    test_url: Option<String>,
    current: CandidateProxy,
    current_region: Option<Region>,
    candidates: Vec<CandidateProxy>,
}

fn is_system_proxy_name(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS"
    )
}

fn provider_name(proxy: &Value) -> Option<String> {
    proxy
        .get("provider-name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn to_candidate_proxy(proxy: &Value) -> Option<CandidateProxy> {
    let name = proxy.get("name").and_then(|v| v.as_str())?;
    if name.is_empty() || is_system_proxy_name(name) {
        return None;
    }
    Some(CandidateProxy {
        name: name.to_string(),
        provider: provider_name(proxy),
        region_id: None,
    })
}

fn failure_key(group: &str, proxy: &str) -> String {
    format!("{group}::{proxy}")
}

fn effective_target_group_names(config: &AutoSwitchConfig) -> Vec<String> {
    if !config.target_groups.is_empty() {
        config.target_groups.clone()
    } else if !config.target_group.is_empty() {
        vec![config.target_group.clone()]
    } else {
        Vec::new()
    }
}

fn initial_state() -> Value {
    json!({
        "running": false,
        "paused": false,
        "checkingActive": false,
        "checkingStandby": false,
        "consecutiveFailures": {},
        "lastDelays": {},
        "buckets": [],
        "unknownProxies": [],
        "excludedProxies": []
    })
}

fn format_delay(entry: Option<&DelayEntry>) -> Option<String> {
    let entry = entry?;
    if entry.alive {
        Some(format!("{}ms", entry.delay.unwrap_or(0.0)))
    } else {
        Some("Timeout".to_string())
    }
}

// ---------------------------------------------------------------------------
// 服务
// ---------------------------------------------------------------------------

pub struct AutoProxySwitchService {
    deps: Arc<dyn AutoSwitchDeps>,
    state: tokio::sync::Mutex<Value>,
    active_timer: tokio::sync::Mutex<Option<TimerHandle>>,
    standby_timer: tokio::sync::Mutex<Option<TimerHandle>>,
    checking_active: AtomicBool,
    checking_standby: AtomicBool,
    timer_generation: AtomicU64,
}

impl AutoProxySwitchService {
    pub fn new(deps: Arc<dyn AutoSwitchDeps>) -> Self {
        AutoProxySwitchService {
            deps,
            state: tokio::sync::Mutex::new(initial_state()),
            active_timer: tokio::sync::Mutex::new(None),
            standby_timer: tokio::sync::Mutex::new(None),
            checking_active: AtomicBool::new(false),
            checking_standby: AtomicBool::new(false),
            timer_generation: AtomicU64::new(0),
        }
    }

    /// `publish`：浅合并 patch 到 state（`{...state, ...patch}`），通知并返回快照。
    async fn publish(&self, patch: Option<Value>) -> Value {
        let mut guard = self.state.lock().await;
        if let Some(p) = patch
            && let (Some(mut obj), Some(patch_obj)) = (guard.as_object().cloned(), p.as_object())
        {
            for (k, v) in patch_obj {
                obj.insert(k.clone(), v.clone());
            }
            *guard = Value::Object(obj);
        }
        let snapshot = guard.clone();
        drop(guard);
        self.deps.notify(snapshot.clone());
        snapshot
    }

    /// 直接改 state 的某几个顶层字段（对照多个 `state = {...state, ...}` 点）。
    async fn mutate_state(&self, f: impl FnOnce(&mut serde_json::Map<String, Value>)) {
        let mut guard = self.state.lock().await;
        if let Some(obj) = guard.as_object_mut() {
            f(obj);
        }
    }

    async fn stop_timers(&self) {
        {
            let mut a = self.active_timer.lock().await;
            if let Some(h) = a.take() {
                self.deps.clear_timer(h);
            }
        }
        {
            let mut s = self.standby_timer.lock().await;
            if let Some(h) = s.take() {
                self.deps.clear_timer(h);
            }
        }
    }

    async fn config(&self) -> Result<AutoSwitchConfig, String> {
        let app_config = self.deps.get_app_config().await?;
        Ok(normalize_auto_switch_config(
            app_config.get("proxyAutoSwitch"),
        ))
    }

    async fn load_target_group_context(
        &self,
        config: &AutoSwitchConfig,
        group_name: Option<&str>,
    ) -> Result<Option<TargetGroupContext>, String> {
        let target_name = group_name
            .map(|s| s.to_string())
            .unwrap_or_else(|| config.target_group.clone());
        if target_name.is_empty() {
            self.publish(Some(json!({
                "running": config.enabled,
                "paused": true,
                "lastError": "未选择目标代理组"
            })))
            .await;
            return Ok(None);
        }

        let groups = self.deps.mihomo_groups(true).await?;
        let group = groups
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|g| g.get("name").and_then(|n| n.as_str()) == Some(target_name.as_str()))
            })
            .cloned();
        let Some(group) = group else {
            self.publish(Some(json!({
                "running": config.enabled,
                "paused": true,
                "currentGroup": target_name,
                "lastError": format!("目标代理组 {target_name} 不存在")
            })))
            .await;
            return Ok(None);
        };

        let raw_candidates: Vec<CandidateProxy> = group
            .get("all")
            .and_then(|a| a.as_array())
            .map(|arr| arr.iter().filter_map(to_candidate_proxy).collect())
            .unwrap_or_default();
        let bucket_result = build_region_buckets(
            &raw_candidates
                .iter()
                .map(|c| (c.name.clone(), c.provider.clone()))
                .collect::<Vec<_>>(),
            &config.regions,
            &config.exclude_patterns,
        );
        let candidates = bucket_result.candidates;
        let now_name = group.get("now").and_then(|n| n.as_str()).unwrap_or("");
        let current = candidates
            .iter()
            .find(|c| c.name == now_name)
            .cloned()
            .or_else(|| raw_candidates.iter().find(|c| c.name == now_name).cloned())
            .unwrap_or(CandidateProxy {
                name: now_name.to_string(),
                provider: None,
                region_id: None,
            });
        let current_region = classify_proxy_region(&current.name, &config.regions).cloned();

        self.publish(Some(json!({
            "running": config.enabled,
            "paused": false,
            "currentGroup": group.get("name").and_then(|n| n.as_str()).unwrap_or(""),
            "currentProxy": current.name,
            "currentRegion": current_region.as_ref().map(|r| r.name.clone()),
            "buckets": bucket_result.buckets,
            "unknownProxies": bucket_result.unknown_proxies,
            "excludedProxies": bucket_result.excluded_proxies,
            "lastError": Value::Null
        })))
        .await;

        let current = CandidateProxy {
            region_id: current
                .region_id
                .clone()
                .or_else(|| current_region.as_ref().map(|r| r.id.clone())),
            ..current
        };

        Ok(Some(TargetGroupContext {
            group_name: group
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or(&target_name)
                .to_string(),
            test_url: group
                .get("testUrl")
                .and_then(|t| t.as_str())
                .map(|s| s.to_string()),
            current,
            current_region,
            candidates,
        }))
    }

    async fn check_one_proxy_once(
        &self,
        proxy: &CandidateProxy,
        max_delay_ms: u64,
        test_url: Option<&str>,
    ) -> DelayEntry {
        let time = now_iso(self.deps.now());
        match self
            .deps
            .mihomo_proxy_delay(&proxy.name, test_url, proxy.provider.as_deref())
            .await
        {
            Ok(result) => delay_entry_from_result(Some(result), max_delay_ms, time),
            Err(e) => delay_entry_error(e, time),
        }
    }

    async fn check_one_proxy(
        &self,
        proxy: &CandidateProxy,
        max_delay_ms: u64,
        test_url: Option<&str>,
        retry_timeout_once: bool,
    ) -> DelayEntry {
        let first = self
            .check_one_proxy_once(proxy, max_delay_ms, test_url)
            .await;
        let final_entry =
            if (first.delay.unwrap_or(0.0) <= 0.0 || first.error.is_some()) && retry_timeout_once {
                self.check_one_proxy_once(proxy, max_delay_ms, test_url)
                    .await
            } else {
                first
            };

        let name = proxy.name.clone();
        self.mutate_state(|obj| {
            let delays = obj
                .entry("lastDelays".to_string())
                .or_insert_with(|| json!({}));
            if let Some(m) = delays.as_object_mut() {
                m.insert(name.clone(), final_entry.to_json());
            }
        })
        .await;
        final_entry
    }

    async fn check_candidates_with_limit(
        &self,
        config: &AutoSwitchConfig,
        candidates: &[CandidateProxy],
        test_url: Option<&str>,
    ) {
        let concurrency = config
            .delay_concurrency
            .clamp(MIN_DELAY_CONCURRENCY, MAX_DELAY_CONCURRENCY) as usize;
        let semaphore = Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
        let mut handles = Vec::new();
        for candidate in candidates.iter().cloned() {
            let sem = semaphore.clone();
            let test_url = test_url.map(|s| s.to_string());
            let max_delay_ms = config.max_delay_ms;
            let retry = config.retry_timeout_once;
            let deps = self.deps.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await;
                let mut entry = {
                    let time = now_iso(deps.now());
                    match deps
                        .mihomo_proxy_delay(
                            &candidate.name,
                            test_url.as_deref(),
                            candidate.provider.as_deref(),
                        )
                        .await
                    {
                        Ok(result) => delay_entry_from_result(Some(result), max_delay_ms, time),
                        Err(e) => delay_entry_error(e, time),
                    }
                };
                if (entry.delay.unwrap_or(0.0) <= 0.0 || entry.error.is_some()) && retry {
                    let time = now_iso(deps.now());
                    entry = match deps
                        .mihomo_proxy_delay(
                            &candidate.name,
                            test_url.as_deref(),
                            candidate.provider.as_deref(),
                        )
                        .await
                    {
                        Ok(result) => delay_entry_from_result(Some(result), max_delay_ms, time),
                        Err(e) => delay_entry_error(e, time),
                    };
                }
                (candidate.name, entry)
            }));
        }
        let mut results: Vec<(String, DelayEntry)> = Vec::new();
        for h in handles {
            if let Ok(r) = h.await {
                results.push(r);
            }
        }
        // 统一写回 lastDelays（并发结果）
        self.mutate_state(|obj| {
            let delays = obj
                .entry("lastDelays".to_string())
                .or_insert_with(|| json!({}));
            if let Some(m) = delays.as_object_mut() {
                for (name, entry) in results {
                    m.insert(name, entry.to_json());
                }
            }
        })
        .await;
    }

    async fn mark_active_result(
        &self,
        config: &AutoSwitchConfig,
        proxy: &CandidateProxy,
        entry: &DelayEntry,
        group_name: &str,
    ) -> bool {
        let key = failure_key(group_name, &proxy.name);
        let entry_time = entry.time.clone();
        let mut next = 0u64;
        self.mutate_state(|obj| {
            let failures = obj
                .entry("consecutiveFailures".to_string())
                .or_insert_with(|| json!({}));
            let previous = failures.get(&key).and_then(|v| v.as_u64()).unwrap_or(0);
            next = if entry.alive { 0 } else { previous + 1 };
            if let Some(m) = failures.as_object_mut() {
                m.insert(key.clone(), json!(next));
            }
            obj.insert("lastActiveCheckAt".to_string(), json!(entry_time));
        })
        .await;
        next >= config.failure_threshold
    }

    async fn in_cooldown(&self, config: &AutoSwitchConfig) -> bool {
        let guard = self.state.lock().await;
        let last_switch_at = match guard.get("lastSwitchAt").and_then(|s| s.as_str()) {
            Some(s) => s,
            None => return false,
        };
        let Some(last) = parse_iso_ms(last_switch_at) else {
            return false;
        };
        self.deps.now().timestamp_millis() - last < config.switch_cooldown_sec as i64 * 1000
    }

    fn ordered_regions_for_switch<'a>(
        &self,
        config: &'a AutoSwitchConfig,
        current_region_id: Option<&str>,
    ) -> Vec<&'a Region> {
        let enabled: Vec<&Region> = config.regions.iter().filter(|r| r.enabled).collect();
        let Some(crid) = current_region_id else {
            return enabled;
        };
        let Some(current) = enabled.iter().find(|r| r.id == crid).copied() else {
            return enabled;
        };
        std::iter::once(current)
            .chain(enabled.iter().filter(|r| r.id != crid).copied())
            .collect()
    }

    async fn switch_to_best_candidate(
        &self,
        config: &AutoSwitchConfig,
        context: &TargetGroupContext,
    ) -> Result<(), String> {
        if self.in_cooldown(config).await {
            self.publish(Some(json!({ "lastError": "切换冷却中" })))
                .await;
            return Ok(());
        }

        let ordered_regions =
            self.ordered_regions_for_switch(config, context.current.region_id.as_deref());
        let freshness_ms = config.standby_interval_sec as i64 * 2 * 1000;

        for region in ordered_regions {
            let region_candidates: Vec<CandidateProxy> = context
                .candidates
                .iter()
                .filter(|c| {
                    c.region_id.as_deref() == Some(region.id.as_str())
                        && c.name != context.current.name
                })
                .cloned()
                .collect();
            if region_candidates.is_empty() {
                continue;
            }

            let needs_refresh = {
                let now_ms = self.deps.now().timestamp_millis();
                let guard = self.state.lock().await;
                region_candidates.iter().any(|c| {
                    let entry = guard.get("lastDelays").and_then(|d| d.get(&c.name));
                    let parsed = entry.and_then(|e| {
                        e.get("time")
                            .and_then(|t| t.as_str())
                            .and_then(parse_iso_ms)
                    });
                    !is_delay_cache_fresh_ms(parsed, now_ms, freshness_ms)
                })
            };
            if needs_refresh {
                self.check_candidates_with_limit(
                    config,
                    &region_candidates,
                    context.test_url.as_deref(),
                )
                .await;
            }

            let delays = self.extract_delays().await;
            let selected = choose_best_candidate(
                &region_candidates,
                &AutoSwitchConfig {
                    regions: vec![region.clone()],
                    ..config.clone()
                },
                &delays,
                Some(&context.current.name),
            );
            let Some(selected) = selected else {
                continue;
            };

            self.deps
                .mihomo_change_proxy(&context.group_name, &selected.name)
                .await?;
            if config.close_connections_on_switch {
                let _ = self.deps.mihomo_close_all_connections().await;
            }

            let key = failure_key(&context.group_name, &selected.name);
            let mut failures = {
                let guard = self.state.lock().await;
                guard
                    .get("consecutiveFailures")
                    .cloned()
                    .unwrap_or_else(|| json!({}))
            };
            if let Some(m) = failures.as_object_mut() {
                m.insert(key.clone(), json!(0));
            }
            let last_switch_at = now_iso(self.deps.now());
            let reason = format!(
                "[{}] {} 连续失败，切换到 {}",
                context.group_name, context.current.name, selected.name
            );
            self.publish(Some(json!({
                "currentProxy": selected.name,
                "currentRegion": region.name,
                "lastSwitchAt": last_switch_at,
                "lastSwitchReason": reason,
                "consecutiveFailures": failures,
                "lastError": Value::Null
            })))
            .await;
            return Ok(());
        }

        self.publish(Some(json!({ "lastError": "没有可用候选节点" })))
            .await;
        Ok(())
    }

    async fn extract_delays(&self) -> HashMap<String, DelayEntry> {
        let guard = self.state.lock().await;
        guard
            .get("lastDelays")
            .and_then(|d| d.as_object())
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| {
                        serde_json::from_value::<DelayEntry>(v.clone())
                            .ok()
                            .map(|e| (k.clone(), e))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn run_active_check(&self, config: &AutoSwitchConfig) -> Result<Value, String> {
        if self.checking_active.swap(true, Ordering::AcqRel) {
            return Ok(self.state.lock().await.clone());
        }
        self.publish(Some(json!({ "checkingActive": true }))).await;

        let result = self.run_active_check_inner(config).await;
        self.checking_active.store(false, Ordering::Release);
        self.publish(Some(json!({ "checkingActive": false }))).await;
        result
    }

    async fn run_active_check_inner(&self, config: &AutoSwitchConfig) -> Result<Value, String> {
        let group_names = effective_target_group_names(config);
        if group_names.is_empty() {
            self.publish(Some(json!({
                "running": config.enabled,
                "paused": true,
                "lastError": "未选择目标代理组"
            })))
            .await;
            return Ok(self.state.lock().await.clone());
        }

        let mut group_states: Vec<Value> = Vec::new();
        let mut last_time: Option<String> = None;

        for group_name in group_names.iter() {
            let Some(context) = self
                .load_target_group_context(config, Some(group_name))
                .await?
            else {
                group_states.push(json!({
                    "group": group_name,
                    "lastError": format!("代理组 {group_name} 不可用")
                }));
                continue;
            };

            let entry = self
                .check_one_proxy(
                    &context.current,
                    config.max_delay_ms,
                    context.test_url.as_deref(),
                    false,
                )
                .await;
            last_time = Some(entry.time.clone());
            let should_switch = self
                .mark_active_result(config, &context.current, &entry, group_name)
                .await;
            if should_switch {
                self.switch_to_best_candidate(config, &context).await?;
            }

            let (current_proxy, current_region, last_delay, last_error) = {
                let guard = self.state.lock().await;
                let current_entry = guard
                    .get("lastDelays")
                    .and_then(|d| d.get(&context.current.name));
                let entry = current_entry
                    .and_then(|e| serde_json::from_value::<DelayEntry>(e.clone()).ok());
                (
                    guard
                        .get("currentProxy")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| Some(context.current.name.clone())),
                    guard
                        .get("currentRegion")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| context.current_region.as_ref().map(|r| r.name.clone())),
                    format_delay(entry.as_ref()),
                    guard
                        .get("lastError")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string()),
                )
            };
            let mut gs = json!({ "group": group_name });
            if let Some(v) = current_proxy {
                gs["currentProxy"] = json!(v);
            }
            if let Some(v) = current_region {
                gs["currentRegion"] = json!(v);
            }
            if let Some(v) = last_delay {
                gs["lastDelay"] = json!(v);
            }
            if let Some(v) = last_error {
                gs["lastError"] = json!(v);
            }
            group_states.push(gs);
        }

        if group_names.len() == 1 {
            Ok(self
                .publish(Some(json!({
                    "lastActiveCheckAt": last_time,
                    "groupStates": group_states
                })))
                .await)
        } else {
            Ok(self
                .publish(Some(json!({
                    "lastActiveCheckAt": last_time,
                    "currentGroup": group_names.join(", "),
                    "groupStates": group_states
                })))
                .await)
        }
    }

    async fn run_standby_check(&self, config: &AutoSwitchConfig) -> Result<Value, String> {
        if self.checking_standby.swap(true, Ordering::AcqRel)
            || self.checking_active.load(Ordering::Acquire)
        {
            return Ok(self.state.lock().await.clone());
        }
        self.publish(Some(json!({ "checkingStandby": true }))).await;

        let result = self.run_standby_check_inner(config).await;
        self.checking_standby.store(false, Ordering::Release);
        self.publish(Some(json!({ "checkingStandby": false })))
            .await;
        result
    }

    async fn run_standby_check_inner(&self, config: &AutoSwitchConfig) -> Result<Value, String> {
        let group_names = effective_target_group_names(config);
        if group_names.is_empty() {
            self.publish(Some(json!({
                "running": config.enabled,
                "paused": true,
                "lastError": "未选择目标代理组"
            })))
            .await;
            return Ok(self.state.lock().await.clone());
        }

        for group_name in group_names.iter() {
            let Some(context) = self
                .load_target_group_context(config, Some(group_name))
                .await?
            else {
                continue;
            };
            self.check_candidates_with_limit(
                config,
                &context.candidates,
                context.test_url.as_deref(),
            )
            .await;
        }
        Ok(self
            .publish(Some(json!({
                "lastStandbyCheckAt": now_iso(self.deps.now())
            })))
            .await)
    }

    // ---- 定时调度 ----

    fn schedule_active(self: &Arc<Self>, config: AutoSwitchConfig, generation: u64) {
        let interval_ms = config.active_interval_sec * 1000;
        let next = now_iso(self.deps.now() + chrono::Duration::milliseconds(interval_ms as i64));
        let this = self.clone();
        let handle = self.deps.set_timer(
            Box::new(move || {
                let this = this.clone();
                let config = config.clone();
                Box::pin(async move {
                    let _ = this.run_active_check(&config).await;
                    let running = this
                        .state
                        .lock()
                        .await
                        .get("running")
                        .and_then(|r| r.as_bool())
                        .unwrap_or(false);
                    if running && generation == this.timer_generation.load(Ordering::Acquire) {
                        this.schedule_active(config, generation);
                    }
                })
            }),
            interval_ms,
        );
        // 记录 handle 并发布 nextActiveCheckAt
        tauri::async_runtime::spawn({
            let this = self.clone();
            async move {
                let mut a = this.active_timer.lock().await;
                *a = Some(handle);
                drop(a);
                this.publish(Some(json!({ "nextActiveCheckAt": next })))
                    .await;
            }
        });
    }

    fn schedule_standby(self: &Arc<Self>, config: AutoSwitchConfig, generation: u64) {
        let interval_ms = config.standby_interval_sec * 1000;
        let next = now_iso(self.deps.now() + chrono::Duration::milliseconds(interval_ms as i64));
        let this = self.clone();
        let handle = self.deps.set_timer(
            Box::new(move || {
                let this = this.clone();
                let config = config.clone();
                Box::pin(async move {
                    let _ = this.run_standby_check(&config).await;
                    let running = this
                        .state
                        .lock()
                        .await
                        .get("running")
                        .and_then(|r| r.as_bool())
                        .unwrap_or(false);
                    if running && generation == this.timer_generation.load(Ordering::Acquire) {
                        this.schedule_standby(config, generation);
                    }
                })
            }),
            interval_ms,
        );
        tauri::async_runtime::spawn({
            let this = self.clone();
            async move {
                let mut s = this.standby_timer.lock().await;
                *s = Some(handle);
                drop(s);
                this.publish(Some(json!({ "nextStandbyCheckAt": next })))
                    .await;
            }
        });
    }

    pub async fn get_state(&self) -> Value {
        self.state.lock().await.clone()
    }

    pub async fn start(self: &Arc<Self>) -> Result<Value, String> {
        self.timer_generation.fetch_add(1, Ordering::AcqRel);
        self.stop_timers().await;
        let config = self.config().await?;

        if !config.enabled {
            let mut state = initial_state();
            state["running"] = json!(false);
            state["paused"] = json!(false);
            state["lastError"] = Value::Null;
            *self.state.lock().await = state;
            // 禁用时清理 LoadBalance 覆写（fire-and-forget）
            let this = self.clone();
            tauri::async_runtime::spawn(async move {
                let _ = this.deps.remove_load_balance_override().await;
            });
            return Ok(self.publish(None).await);
        }

        // 负载均衡模式：构建候选节点列表并生成覆写
        if config.load_balance_mode {
            let group_names = effective_target_group_names(&config);
            if !group_names.is_empty() {
                let this = self.clone();
                let config_for_lb = config.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(groups) = this.deps.mihomo_groups(true).await {
                        let group_arr = groups.as_array().cloned().unwrap_or_default();
                        let mut proxy_names: Vec<String> = Vec::new();
                        let mut test_url: Option<String> = None;
                        for group_name in &group_names {
                            let Some(group) = group_arr.iter().find(|g| {
                                g.get("name").and_then(|n| n.as_str()) == Some(group_name.as_str())
                            }) else {
                                continue;
                            };
                            if test_url.is_none() {
                                test_url = group
                                    .get("testUrl")
                                    .and_then(|t| t.as_str())
                                    .map(|s| s.to_string());
                            }
                            if let Some(all) = group.get("all").and_then(|a| a.as_array()) {
                                for member in all {
                                    let Some(candidate) = to_candidate_proxy(member) else {
                                        continue;
                                    };
                                    let excluded = config_for_lb.exclude_patterns.iter().any(|p| {
                                        let source = if p.starts_with('/') {
                                            p.rfind('/')
                                                .filter(|i| *i > 0)
                                                .map(|i| p[1..i].to_string())
                                                .unwrap_or_else(|| p.clone())
                                        } else {
                                            escape_literal(p)
                                        };
                                        build_regex(&source, "i")
                                            .map(|re| re.is_match(&candidate.name))
                                            .unwrap_or(false)
                                    });
                                    if !excluded && !proxy_names.contains(&candidate.name) {
                                        proxy_names.push(candidate.name);
                                    }
                                }
                            }
                        }
                        if !proxy_names.is_empty() {
                            let group_name = if config_for_lb.load_balance_group_name.is_empty() {
                                "自动切换-负载均衡".to_string()
                            } else {
                                config_for_lb.load_balance_group_name.clone()
                            };
                            let _ = this
                                .deps
                                .upsert_load_balance_override(group_name, proxy_names, test_url)
                                .await;
                        }
                    }
                });
            }
        } else {
            let this = self.clone();
            tauri::async_runtime::spawn(async move {
                let _ = this.deps.remove_load_balance_override().await;
            });
        }

        self.publish(Some(json!({
            "running": true,
            "paused": false,
            "lastError": Value::Null
        })))
        .await;
        let generation = self.timer_generation.load(Ordering::Acquire);
        self.schedule_active(config.clone(), generation);
        self.schedule_standby(config, generation);
        Ok(self.state.lock().await.clone())
    }

    pub async fn stop(&self) -> Value {
        self.timer_generation.fetch_add(1, Ordering::AcqRel);
        self.stop_timers().await;
        self.checking_active.store(false, Ordering::Release);
        self.checking_standby.store(false, Ordering::Release);
        self.mutate_state(|obj| {
            obj.insert("running".to_string(), json!(false));
            obj.insert("checkingActive".to_string(), json!(false));
            obj.insert("checkingStandby".to_string(), json!(false));
            obj.remove("nextActiveCheckAt");
            obj.remove("nextStandbyCheckAt");
        })
        .await;
        self.publish(None).await
    }

    pub async fn restart(self: &Arc<Self>) -> Result<Value, String> {
        self.stop().await;
        self.start().await
    }

    pub async fn run_check(self: &Arc<Self>, reason: &str) -> Result<Value, String> {
        let config = self.config().await?;
        match reason {
            "manual" => self.run_standby_check(&config).await,
            "active" => {
                if !config.enabled {
                    return Ok(self
                        .publish(Some(json!({
                            "running": false,
                            "paused": false,
                            "lastError": Value::Null
                        })))
                        .await);
                }
                self.run_active_check(&config).await
            }
            "standby" => self.run_standby_check(&config).await,
            _ => self.run_standby_check(&config).await,
        }
    }

    pub async fn record_recovery(&self, action: &str, at: DateTime<Utc>) -> Value {
        self.publish(Some(json!({
            "lastRecoveryAt": now_iso(at),
            "lastRecoveryAction": action
        })))
        .await
    }
}

fn is_delay_cache_fresh_ms(checked_at: Option<i64>, now_ms: i64, ttl_ms: i64) -> bool {
    let Some(checked_at) = checked_at else {
        return false;
    };
    now_ms - checked_at <= ttl_ms
}

// ---------------------------------------------------------------------------
// 生产依赖（走 Rust config / mihomo / override / factory）
// ---------------------------------------------------------------------------

struct AppDeps {
    app: AppHandle,
}

impl AppDeps {
    fn new(app: AppHandle) -> Self {
        AppDeps { app }
    }
}

impl AutoSwitchDeps for AppDeps {
    fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move { crate::config::app::get_app_config_impl(&self.app, false).await })
    }
    fn mihomo_groups(&self, include_hidden: bool) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move { crate::mihomo_api::mihomo_groups(&self.app, include_hidden).await })
    }
    fn mihomo_proxy_delay(
        &self,
        proxy: &str,
        url: Option<&str>,
        provider: Option<&str>,
    ) -> BoxFuture<'_, Result<Value, String>> {
        let proxy = proxy.to_string();
        let url = url.map(|s| s.to_string());
        let provider = provider.map(|s| s.to_string());
        let app = self.app.clone();
        Box::pin(
            async move { crate::mihomo_api::mihomo_proxy_delay(&app, &proxy, url, provider).await },
        )
    }
    fn mihomo_change_proxy(
        &self,
        group: &str,
        proxy: &str,
    ) -> BoxFuture<'_, Result<Value, String>> {
        let group = group.to_string();
        let proxy = proxy.to_string();
        Box::pin(async move { crate::mihomo_api::mihomo_change_proxy(&group, &proxy).await })
    }
    fn mihomo_close_all_connections(&self) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move { crate::mihomo_api::mihomo_close_all_connections().await })
    }
    fn notify(&self, state: Value) {
        let _ = self.app.emit("autoProxySwitchUpdated", state);
    }
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
    fn set_timer(&self, cb: TimerCallback, timeout_ms: u64) -> TimerHandle {
        crate::timers::spawn_timer(cb, timeout_ms)
    }
    fn clear_timer(&self, handle: TimerHandle) {
        crate::timers::clear_timer(handle);
    }
    fn upsert_load_balance_override(
        &self,
        group_name: String,
        proxy_names: Vec<String>,
        test_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            upsert_load_balance_override(&self.app, &group_name, &proxy_names, test_url.as_deref())
                .await
        })
    }
    fn remove_load_balance_override(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move { remove_load_balance_override(&self.app).await })
    }
}

// ---------------------------------------------------------------------------
// 负载均衡覆写注入（对照 upsertLoadBalanceOverride / removeLoadBalanceOverride）
// ---------------------------------------------------------------------------

fn build_load_balance_override_script(
    group_name: &str,
    proxy_names: &[String],
    test_url: Option<&str>,
) -> String {
    let escaped_group_name = serde_json::to_string(group_name).unwrap_or_default();
    let escaped_proxies = serde_json::to_string(proxy_names).unwrap_or_else(|_| "[]".to_string());
    let test_url_line = test_url
        .map(|u| {
            format!(
                "\n      'url': {},",
                serde_json::to_string(u).unwrap_or_default()
            )
        })
        .unwrap_or_default();
    format!(
        "function main(config) {{\n  var groupName = {escaped_group_name};\n  var proxies = {escaped_proxies};\n  if (!Array.isArray(config['proxy-groups'])) config['proxy-groups'] = [];\n  var existing = config['proxy-groups'].findIndex(function(g) {{ return g.name === groupName; }});\n  var group = {{\n    name: groupName,\n    type: 'load-balance',\n    proxies: proxies,\n    strategy: 'consistent-hashing',{test_url_line}\n    'lazy': false\n  }};\n  if (existing >= 0) {{\n    config['proxy-groups'][existing] = group;\n  }} else {{\n    config['proxy-groups'].push(group);\n  }}\n  return config;\n}}\n"
    )
}

async fn upsert_load_balance_override(
    app: &AppHandle,
    group_name: &str,
    proxy_names: &[String],
    test_url: Option<&str>,
) -> Result<(), String> {
    let script = build_load_balance_override_script(group_name, proxy_names, test_url);
    let existing =
        crate::config::overrides::get_override_item_impl(app, LOAD_BALANCE_OVERRIDE_ID.to_string())
            .await?;
    if existing.is_some() {
        // `setOverride(id, 'js', script)`
        let dir = crate::paths::data_dir(app)?;
        let path = crate::paths::override_path(&dir, LOAD_BALANCE_OVERRIDE_ID, "js")?;
        crate::fsutil::atomic_write_async(path, script.into_bytes()).await?;
    } else {
        crate::config::overrides::add_override_item_impl(
            app,
            serde_json::json!({
                "id": LOAD_BALANCE_OVERRIDE_ID,
                "type": "local",
                "ext": "js",
                "name": "自动切换-负载均衡",
                "global": true,
                "file": script
            }),
        )
        .await?;
    }
    crate::factory::generate_profile_impl(app, None, Default::default()).await?;
    Ok(())
}

async fn remove_load_balance_override(app: &AppHandle) -> Result<(), String> {
    let existing =
        crate::config::overrides::get_override_item_impl(app, LOAD_BALANCE_OVERRIDE_ID.to_string())
            .await?;
    if existing.is_none() {
        return Ok(());
    }
    crate::config::overrides::remove_override_item_impl(app, LOAD_BALANCE_OVERRIDE_ID.to_string())
        .await?;
    crate::factory::generate_profile_impl(app, None, Default::default()).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 全局单例 + tauri 命令 + 启动入口
// ---------------------------------------------------------------------------

static SERVICE: std::sync::OnceLock<Arc<AutoProxySwitchService>> = std::sync::OnceLock::new();

pub(crate) fn service() -> Arc<AutoProxySwitchService> {
    SERVICE
        .get_or_init(|| {
            let app = crate::events::latest_app_handle().expect("no app handle for auto-switch");
            Arc::new(AutoProxySwitchService::new(Arc::new(AppDeps::new(app))))
        })
        .clone()
}

/// 核心就绪后由 lib.rs 调用（对照 startup.ts 的 startAutoProxySwitch）。
pub async fn start_auto_proxy_switch() -> Result<Value, String> {
    let svc = service();
    svc.start().await
}

/// `getAutoProxySwitchState` channel。
#[tauri::command]
pub async fn get_auto_proxy_switch_state_cmd() -> Result<Value, String> {
    Ok(service().get_state().await)
}

/// `restartAutoProxySwitch` channel。
#[tauri::command]
pub async fn restart_auto_proxy_switch_cmd() -> Result<Value, String> {
    let svc = service();
    svc.restart().await
}

/// `runAutoProxySwitchCheck` channel。
#[tauri::command]
pub async fn run_auto_proxy_switch_check_cmd(reason: Option<String>) -> Result<Value, String> {
    let svc = service();
    svc.run_check(reason.as_deref().unwrap_or("manual")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(id: &str, name: &str, patterns: Vec<&str>, enabled: bool) -> Region {
        Region {
            id: id.to_string(),
            name: name.to_string(),
            patterns: patterns.iter().map(|s| s.to_string()).collect(),
            enabled,
        }
    }

    #[test]
    fn normalizes_missing_values_and_clamps_unsafe_intervals() {
        let v = normalize_auto_switch_config(Some(&json!({
            "activeIntervalSec": 1,
            "failureThreshold": 0
        })));
        assert_eq!(v.active_interval_sec, 5);
        assert_eq!(v.standby_interval_sec, 300);
        assert_eq!(v.failure_threshold, 1);
        assert!(!v.regions.is_empty());
    }

    #[test]
    fn timeout_delay_is_zero_not_null() {
        // 对照 TS `delayEntryFromResult`：缺失/错误时 delay 记为 0（而非 null），
        // 否则前端把 null 写入 history[].delay，`null.toString()` 抛错且破坏超时/不可用样式。
        let time = "2026-08-27T00:00:00.000Z".to_string();
        let from_result = delay_entry_from_result(None, 800, time.clone());
        assert_eq!(from_result.delay, Some(0.0));
        assert!(!from_result.alive);
        assert_eq!(from_result.to_json()["delay"], json!(0.0));

        let err = delay_entry_error("timeout".to_string(), time);
        assert_eq!(err.delay, Some(0.0));
        assert!(!err.alive);
        assert_eq!(err.to_json()["delay"], json!(0.0));
    }

    #[test]
    fn missing_delay_field_defaults_to_zero() {
        // 对照 TS `result?.delay ?? 0`：返回成功但无 delay 字段时按 0 处理。
        let time = "2026-08-27T00:00:00.000Z".to_string();
        let entry = delay_entry_from_result(Some(json!({})), 800, time);
        assert_eq!(entry.delay, Some(0.0));
        assert!(!entry.alive);
    }

    #[test]
    fn normalizes_recovery_options_and_excluded_patterns() {
        let v = normalize_auto_switch_config(Some(&json!({
            "delayConcurrency": 99,
            "retryTimeoutOnce": false,
            "excludePatterns": [" HK ", "", "/倍率/i"]
        })));
        assert_eq!(v.delay_concurrency, 20);
        assert!(!v.retry_timeout_once);
        assert_eq!(v.exclude_patterns, vec!["HK", "/倍率/i"]);
    }

    #[test]
    fn normalizes_invalid_region_entries_without_throw() {
        let v = normalize_auto_switch_config(Some(&json!({
            "regions": [null, {}, { "id": "custom", "patterns": [" US ", ""], "name": null }]
        })));
        assert_eq!(
            v.regions,
            vec![region("custom", "custom", vec!["US"], true)]
        );
    }

    #[test]
    fn classifies_by_keyword_using_region_priority() {
        let regions = vec![
            region("us", "美国", vec!["US", "美国"], true),
            region("jp", "日本", vec!["/JP|日本/i"], true),
        ];
        assert_eq!(
            classify_proxy_region("US-01 日本备份", &regions).map(|r| r.id.as_str()),
            Some("us")
        );
    }

    #[test]
    fn classifies_by_slash_regex() {
        let regions = vec![
            region("us", "美国", vec!["US", "美国"], true),
            region("jp", "日本", vec!["/JP|日本/i"], true),
        ];
        assert_eq!(
            classify_proxy_region("JP Tokyo 01", &regions).map(|r| r.id.as_str()),
            Some("jp")
        );
    }

    #[test]
    fn ignores_invalid_slash_regex() {
        let regions = vec![
            region("broken", "坏规则", vec!["/[abc/"], true),
            region("us", "美国", vec!["US"], true),
        ];
        assert_eq!(
            classify_proxy_region("US-01", &regions).map(|r| r.id.as_str()),
            Some("us")
        );
    }

    #[test]
    fn rejects_timeout_and_over_threshold_delays() {
        assert!(!is_delay_usable(None, 800));
        assert!(!is_delay_usable(Some(0.0), 800));
        assert!(!is_delay_usable(Some(801.0), 800));
        assert!(is_delay_usable(Some(120.0), 800));
    }

    #[test]
    fn builds_buckets_and_keeps_provider() {
        let regions = vec![
            region("us", "美国", vec!["US", "美国"], true),
            region("jp", "日本", vec!["/JP|日本/i"], true),
        ];
        let result = build_region_buckets(
            &[
                ("US-01".to_string(), Some("provider-a".to_string())),
                ("JP-01".to_string(), None),
                ("Premium-01".to_string(), None),
            ],
            &regions,
            &[],
        );
        let us = result
            .candidates
            .iter()
            .find(|c| c.name == "US-01")
            .unwrap();
        assert_eq!(us.provider.as_deref(), Some("provider-a"));
        assert!(
            result
                .buckets
                .iter()
                .find(|b| b.id == "us")
                .unwrap()
                .proxies
                .contains(&"US-01".to_string())
        );
        assert_eq!(result.unknown_proxies, vec!["Premium-01".to_string()]);
    }

    #[test]
    fn excludes_proxies_before_region_bucketing() {
        let regions = vec![
            region("us", "美国", vec!["US", "美国"], true),
            region("jp", "日本", vec!["/JP|日本/i"], true),
        ];
        let result = build_region_buckets(
            &[
                ("US-01".to_string(), None),
                ("US-HK-relay".to_string(), None),
                ("JP-5x".to_string(), None),
            ],
            &regions,
            &["HK".to_string(), "/5x/i".to_string()],
        );
        assert_eq!(
            result
                .candidates
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["US-01"]
        );
        assert_eq!(
            result.excluded_proxies,
            vec![
                ExcludedProxy {
                    name: "US-HK-relay".to_string(),
                    pattern: "HK".to_string()
                },
                ExcludedProxy {
                    name: "JP-5x".to_string(),
                    pattern: "/5x/i".to_string()
                }
            ]
        );
    }

    #[test]
    fn ignores_invalid_exclusion_regex() {
        let regions = vec![region("us", "美国", vec!["US"], true)];
        let result = build_region_buckets(
            &[("US-01".to_string(), None)],
            &regions,
            &["/[abc/".to_string()],
        );
        assert_eq!(
            result
                .candidates
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["US-01"]
        );
        assert!(result.excluded_proxies.is_empty());
    }

    #[test]
    fn chooses_lowest_delay_in_highest_priority_region() {
        let config = AutoSwitchConfig {
            enabled: true,
            target_group: "PROXY".to_string(),
            ..AutoSwitchConfig::default()
        };
        let regions = vec![
            region("us", "美国", vec!["US"], true),
            region("jp", "日本", vec!["JP"], true),
        ];
        let config = AutoSwitchConfig {
            regions: regions.clone(),
            ..config
        };
        let mut delays = HashMap::new();
        for (name, d, alive) in [
            ("US-01", 900.0, false),
            ("US-02", 100.0, true),
            ("JP-01", 50.0, true),
        ] {
            delays.insert(
                name.to_string(),
                DelayEntry {
                    delay: Some(d),
                    time: "2026-08-27T00:00:00.000Z".to_string(),
                    alive,
                    error: None,
                },
            );
        }
        let selected = choose_best_candidate(
            &[
                CandidateProxy {
                    name: "US-01".to_string(),
                    provider: None,
                    region_id: Some("us".to_string()),
                },
                CandidateProxy {
                    name: "US-02".to_string(),
                    provider: None,
                    region_id: Some("us".to_string()),
                },
                CandidateProxy {
                    name: "JP-01".to_string(),
                    provider: None,
                    region_id: Some("jp".to_string()),
                },
            ],
            &config,
            &delays,
            None,
        );
        assert_eq!(selected.map(|c| c.name), Some("US-02".to_string()));
    }

    #[test]
    fn falls_back_to_next_region() {
        let config = AutoSwitchConfig {
            regions: vec![
                region("us", "美国", vec!["US"], true),
                region("jp", "日本", vec!["JP"], true),
            ],
            ..AutoSwitchConfig::default()
        };
        let mut delays = HashMap::new();
        for (name, d, alive) in [("US-01", 900.0, false), ("JP-01", 120.0, true)] {
            delays.insert(
                name.to_string(),
                DelayEntry {
                    delay: Some(d),
                    time: "2026-08-27T00:00:00.000Z".to_string(),
                    alive,
                    error: None,
                },
            );
        }
        let selected = choose_best_candidate(
            &[
                CandidateProxy {
                    name: "US-01".to_string(),
                    provider: None,
                    region_id: Some("us".to_string()),
                },
                CandidateProxy {
                    name: "JP-01".to_string(),
                    provider: None,
                    region_id: Some("jp".to_string()),
                },
            ],
            &config,
            &delays,
            None,
        );
        assert_eq!(selected.map(|c| c.name), Some("JP-01".to_string()));
    }

    #[test]
    fn does_not_choose_current_proxy_again() {
        let config = AutoSwitchConfig {
            regions: vec![region("us", "美国", vec!["US"], true)],
            ..AutoSwitchConfig::default()
        };
        let mut delays = HashMap::new();
        for (name, d) in [("US-01", 10.0), ("US-02", 100.0)] {
            delays.insert(
                name.to_string(),
                DelayEntry {
                    delay: Some(d),
                    time: "2026-08-27T00:00:00.000Z".to_string(),
                    alive: true,
                    error: None,
                },
            );
        }
        let selected = choose_best_candidate(
            &[
                CandidateProxy {
                    name: "US-01".to_string(),
                    provider: None,
                    region_id: Some("us".to_string()),
                },
                CandidateProxy {
                    name: "US-02".to_string(),
                    provider: None,
                    region_id: Some("us".to_string()),
                },
            ],
            &config,
            &delays,
            Some("US-01"),
        );
        assert_eq!(selected.map(|c| c.name), Some("US-02".to_string()));
    }

    // ---- 服务决策测试（DI mock，对照 autoProxySwitch.test.ts） ----

    type DelayImpl = Box<dyn FnMut(&str) -> Result<Value, String> + Send>;

    struct MockState {
        app_config: std::sync::Mutex<Value>,
        groups: std::sync::Mutex<Value>,
        delay_impl: std::sync::Mutex<DelayImpl>,
        delay_calls: std::sync::Mutex<Vec<String>>,
        change_calls: std::sync::Mutex<Vec<(String, String)>>,
        close_calls: std::sync::atomic::AtomicU64,
        now: DateTime<Utc>,
        timers: std::sync::Mutex<Vec<TimerCallback>>,
    }

    impl MockState {
        fn new() -> Self {
            MockState {
                app_config: std::sync::Mutex::new(Value::Null),
                groups: std::sync::Mutex::new(Value::Null),
                delay_impl: std::sync::Mutex::new(Box::new(|_| Ok(json!({ "delay": 0 })))),
                delay_calls: std::sync::Mutex::new(Vec::new()),
                change_calls: std::sync::Mutex::new(Vec::new()),
                close_calls: std::sync::atomic::AtomicU64::new(0),
                now: DateTime::<Utc>::from_timestamp_millis(1_793_000_000_000).unwrap(),
                timers: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    struct MockDeps {
        state: Arc<MockState>,
    }

    impl AutoSwitchDeps for MockDeps {
        fn get_app_config(&self) -> BoxFuture<'_, Result<Value, String>> {
            let v = self.state.app_config.lock().unwrap().clone();
            Box::pin(async move { Ok(v) })
        }
        fn mihomo_groups(&self, _include_hidden: bool) -> BoxFuture<'_, Result<Value, String>> {
            let v = self.state.groups.lock().unwrap().clone();
            Box::pin(async move { Ok(v) })
        }
        fn mihomo_proxy_delay(
            &self,
            proxy: &str,
            _url: Option<&str>,
            _provider: Option<&str>,
        ) -> BoxFuture<'_, Result<Value, String>> {
            let name = proxy.to_string();
            self.state.delay_calls.lock().unwrap().push(name.clone());
            let result = self.state.delay_impl.lock().unwrap()(&name);
            Box::pin(async move { result })
        }
        fn mihomo_change_proxy(
            &self,
            group: &str,
            proxy: &str,
        ) -> BoxFuture<'_, Result<Value, String>> {
            self.state
                .change_calls
                .lock()
                .unwrap()
                .push((group.to_string(), proxy.to_string()));
            Box::pin(async move { Ok(json!({})) })
        }
        fn mihomo_close_all_connections(&self) -> BoxFuture<'_, Result<Value, String>> {
            self.state
                .close_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move { Ok(json!(null)) })
        }
        fn notify(&self, _state: Value) {}
        fn now(&self) -> DateTime<Utc> {
            self.state.now
        }
        fn set_timer(&self, cb: TimerCallback, _timeout_ms: u64) -> TimerHandle {
            let mut t = self.state.timers.lock().unwrap();
            t.push(cb);
            TimerHandle(t.len() as u64)
        }
        fn clear_timer(&self, _handle: TimerHandle) {}
    }

    fn base_config() -> Value {
        json!({
            "proxyAutoSwitch": {
                "enabled": true,
                "targetGroup": "PROXY",
                "activeIntervalSec": 15,
                "standbyIntervalSec": 300,
                "switchCooldownSec": 180,
                "maxDelayMs": 800,
                "failureThreshold": 2,
                "closeConnectionsOnSwitch": true,
                "delayConcurrency": 4,
                "retryTimeoutOnce": true,
                "excludePatterns": [],
                "regions": [
                    { "id": "us", "name": "美国", "patterns": ["US"], "enabled": true },
                    { "id": "jp", "name": "日本", "patterns": ["JP"], "enabled": true }
                ]
            }
        })
    }

    fn proxy_json(name: &str, provider: Option<&str>) -> Value {
        match provider {
            Some(p) => json!({ "name": name, "provider-name": p }),
            None => json!({ "name": name }),
        }
    }

    fn group_json(now: &str, all: &[Value]) -> Value {
        json!({
            "name": "PROXY",
            "now": now,
            "all": all,
            "testUrl": "https://group.example/generate_204"
        })
    }

    fn base_groups() -> Value {
        json!([group_json(
            "US-01",
            &[
                proxy_json("US-01", None),
                proxy_json("US-02", Some("provider-a")),
                proxy_json("JP-01", None)
            ]
        )])
    }

    fn make_service(state: Arc<MockState>) -> Arc<AutoProxySwitchService> {
        Arc::new(AutoProxySwitchService::new(Arc::new(MockDeps { state })))
    }

    fn clear_delay_calls(state: &Arc<MockState>) {
        state.delay_calls.lock().unwrap().clear();
    }

    #[tokio::test]
    async fn switches_lower_latency_same_region_after_consecutive_failures() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|name: &str| {
            let d = match name {
                "US-01" => 1200,
                "US-02" => 100,
                "JP-01" => 50,
                _ => 0,
            };
            Ok(json!({ "delay": d }))
        });
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();
        svc.run_check("active").await.unwrap();

        let changes = state.change_calls.lock().unwrap().clone();
        assert_eq!(changes, vec![("PROXY".to_string(), "US-02".to_string())]);
        assert_eq!(
            state.close_calls.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn service_falls_back_to_next_region() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|name: &str| {
            let d = match name {
                "US-01" => 1200,
                "US-02" => 0,
                "JP-01" => 120,
                _ => 0,
            };
            Ok(json!({ "delay": d }))
        });
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();
        svc.run_check("active").await.unwrap();

        let changes = state.change_calls.lock().unwrap().clone();
        assert_eq!(changes, vec![("PROXY".to_string(), "JP-01".to_string())]);
    }

    #[tokio::test]
    async fn retries_timed_out_candidate_once() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        let attempts: Arc<std::sync::Mutex<std::collections::HashMap<String, u32>>> =
            Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        {
            let attempts = attempts.clone();
            *state.delay_impl.lock().unwrap() = Box::new(move |name: &str| {
                let mut a = attempts.lock().unwrap();
                let n = a.entry(name.to_string()).or_insert(0);
                *n += 1;
                let d = match name {
                    "US-01" => 1200,
                    "US-02" if *n == 1 => 0,
                    "US-02" => 100,
                    _ => 0,
                };
                Ok(json!({ "delay": d }))
            });
        }
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();
        svc.run_check("active").await.unwrap();

        let changes = state.change_calls.lock().unwrap().clone();
        assert_eq!(changes, vec![("PROXY".to_string(), "US-02".to_string())]);
    }

    #[tokio::test]
    async fn does_not_retry_active_proxy_health_check() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = {
            let mut c = base_config();
            c["proxyAutoSwitch"]["failureThreshold"] = json!(1);
            c
        };
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        let attempts: Arc<std::sync::Mutex<std::collections::HashMap<String, u32>>> =
            Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        {
            let attempts = attempts.clone();
            *state.delay_impl.lock().unwrap() = Box::new(move |name: &str| {
                let mut a = attempts.lock().unwrap();
                let n = a.entry(name.to_string()).or_insert(0);
                *n += 1;
                let d = match name {
                    "US-01" if *n == 1 => 0,
                    "US-01" => 100,
                    "US-02" => 100,
                    _ => 0,
                };
                Ok(json!({ "delay": d }))
            });
        }
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();

        let changes = state.change_calls.lock().unwrap().clone();
        assert_eq!(changes, vec![("PROXY".to_string(), "US-02".to_string())]);
        // active proxy 只测了一次
        let calls = state.delay_calls.lock().unwrap().clone();
        let us01_calls = calls.iter().filter(|c| c.as_str() == "US-01").count();
        assert_eq!(us01_calls, 1);
    }

    #[tokio::test]
    async fn does_not_retry_candidates_when_retry_disabled() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = {
            let mut c = base_config();
            c["proxyAutoSwitch"]["failureThreshold"] = json!(1);
            c["proxyAutoSwitch"]["retryTimeoutOnce"] = json!(false);
            c
        };
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        let attempts: Arc<std::sync::Mutex<std::collections::HashMap<String, u32>>> =
            Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        {
            let attempts = attempts.clone();
            *state.delay_impl.lock().unwrap() = Box::new(move |name: &str| {
                let mut a = attempts.lock().unwrap();
                let n = a.entry(name.to_string()).or_insert(0);
                *n += 1;
                let d = match name {
                    "US-01" => 1200,
                    "US-02" if *n == 1 => 0,
                    "US-02" => 100,
                    _ => 0,
                };
                Ok(json!({ "delay": d }))
            });
        }
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();

        assert!(state.change_calls.lock().unwrap().is_empty());
        // US-02 只测了一次
        let calls = state.delay_calls.lock().unwrap().clone();
        let us02_calls = calls.iter().filter(|c| c.as_str() == "US-02").count();
        assert_eq!(us02_calls, 1);
    }

    #[tokio::test]
    async fn does_not_retry_candidates_above_threshold() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = {
            let mut c = base_config();
            c["proxyAutoSwitch"]["failureThreshold"] = json!(1);
            c
        };
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|name: &str| {
            let d = match name {
                "US-01" => 1200,
                "US-02" => 1200,
                _ => 0,
            };
            Ok(json!({ "delay": d }))
        });
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();

        assert!(state.change_calls.lock().unwrap().is_empty());
        let calls = state.delay_calls.lock().unwrap().clone();
        let us02_calls = calls.iter().filter(|c| c.as_str() == "US-02").count();
        assert_eq!(us02_calls, 1);
    }

    #[tokio::test]
    async fn uses_auto_switch_delay_concurrency() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|_name: &str| Ok(json!({ "delay": 100 })));
        let svc = make_service(state.clone());

        svc.run_check("standby").await.unwrap();

        // standby 会测全部 3 个候选（US-01 / US-02 / JP-01），并发上限由 Semaphore 内全实现
        let calls = state.delay_calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 3);
    }

    #[tokio::test]
    async fn does_not_switch_while_in_cooldown() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|name: &str| {
            let d = match name {
                "US-01" => 1200,
                "US-02" => 100,
                _ => 0,
            };
            Ok(json!({ "delay": d }))
        });
        let svc = make_service(state.clone());

        svc.run_check("active").await.unwrap();
        svc.run_check("active").await.unwrap();
        state.change_calls.lock().unwrap().clear();
        svc.run_check("active").await.unwrap();
        svc.run_check("active").await.unwrap();

        assert!(state.change_calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn manual_check_refreshes_even_when_disabled() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = {
            let mut c = base_config();
            c["proxyAutoSwitch"]["enabled"] = json!(false);
            c
        };
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|name: &str| {
            let d = match name {
                "US-01" => 1200,
                "US-02" => 100,
                "JP-01" => 80,
                _ => 0,
            };
            Ok(json!({ "delay": d }))
        });
        let svc = make_service(state.clone());

        let state_json = svc.run_check("manual").await.unwrap();

        assert!(state.change_calls.lock().unwrap().is_empty());
        assert_eq!(
            state_json.get("running").and_then(|v| v.as_bool()),
            Some(false)
        );
        let us02_delay = state_json
            .get("lastDelays")
            .and_then(|d| d.get("US-02"))
            .and_then(|e| e.get("delay"))
            .and_then(|d| d.as_f64());
        assert_eq!(us02_delay, Some(100.0));
    }

    #[tokio::test]
    async fn standby_refreshes_delay_cache_without_switching() {
        let state = Arc::new(MockState::new());
        *state.app_config.lock().unwrap() = base_config();
        *state.groups.lock().unwrap() = base_groups();
        clear_delay_calls(&state);
        *state.delay_impl.lock().unwrap() = Box::new(|_name: &str| Ok(json!({ "delay": 100 })));
        let svc = make_service(state.clone());

        let state_json = svc.run_check("standby").await.unwrap();

        assert!(state.change_calls.lock().unwrap().is_empty());
        let us02 = state_json.get("lastDelays").and_then(|d| d.get("US-02"));
        assert_eq!(
            us02.and_then(|e| e.get("alive")).and_then(|a| a.as_bool()),
            Some(true)
        );
    }
}

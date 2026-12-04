//! 节点测速结果缓存。
//!
//! mihomo 只把测速历史存在内存里，内核一重启（切换内核、改需要重启的设置、自动恢复）
//! 所有节点的 `history` / `extra` 就清空，界面上的延迟全部变回「测试」。
//! 这里记录每个节点最近一次测速结果（按测试 URL 区分），内核返回的节点没有历史时补回去。
//!
//! 持久化到 `data/delay-cache.json`：启动时读回，测速后最多每 5 秒写一次（原子写），
//! 这样重新打开 app 也能立刻看到上次的测速结果。

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use serde_json::{Value, json};

/// 单条测速记录，与内核 `history` 元素格式一致。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DelayEntry {
    pub time: String,
    pub delay: u64,
}

impl DelayEntry {
    fn to_value(&self) -> Value {
        json!({ "time": self.time, "delay": self.delay })
    }
}

/// 每个节点保留的历史条数上限（环形缓冲）。
pub const HISTORY_LIMIT: usize = 20;

/// 节点名 → (测试 URL → 历史记录环形缓冲，最新在后)。
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct DelayCache {
    entries: HashMap<String, HashMap<String, VecDeque<DelayEntry>>>,
}

/// 最近一次结果：任意 URL 里 `time` 最新的那条。
fn latest_entry(by_url: &HashMap<String, VecDeque<DelayEntry>>) -> Option<&DelayEntry> {
    by_url
        .values()
        .filter_map(|h| h.back())
        .max_by(|a, b| a.time.cmp(&b.time))
}

impl DelayCache {
    /// 记录一次测速。`delay` 为 0 表示超时，同样记录（与内核行为一致）。
    /// 每个 URL 只保留最近 `HISTORY_LIMIT` 条。
    pub fn record(&mut self, proxy: &str, url: &str, entry: DelayEntry) {
        let history = self
            .entries
            .entry(proxy.to_string())
            .or_default()
            .entry(url.to_string())
            .or_default();
        history.push_back(entry);
        while history.len() > HISTORY_LIMIT {
            history.pop_front();
        }
    }

    /// 读取一个节点的历史（合并所有 URL，按时间排序，最新在后）。
    pub fn history_of(&self, proxy: &str) -> Vec<DelayEntry> {
        let Some(by_url) = self.entries.get(proxy) else {
            return Vec::new();
        };
        let mut all: Vec<DelayEntry> = by_url.values().flatten().cloned().collect();
        all.sort_by(|a, b| a.time.cmp(&b.time));
        all.truncate(HISTORY_LIMIT);
        all
    }

    /// 给内核返回的单个节点补测速历史：内核已有历史的字段不动，只补空缺的。
    ///
    /// - `history` 为空时，用该节点最近一次（任意 URL）的结果补一条；
    /// - `extra[url].history` 缺失或为空时，用该 URL 的结果补一条。
    pub fn fill_proxy(&self, proxy: &mut Value) {
        let Some(name) = proxy.get("name").and_then(|n| n.as_str()) else {
            return;
        };
        let Some(by_url) = self.entries.get(name) else {
            return;
        };
        let Some(obj) = proxy.as_object_mut() else {
            return;
        };

        let history_empty = obj
            .get("history")
            .and_then(|h| h.as_array())
            .is_none_or(|a| a.is_empty());
        if history_empty && let Some(latest) = latest_entry(by_url) {
            obj.insert("history".into(), json!([latest.to_value()]));
        }

        let extra = obj.entry("extra").or_insert_with(|| json!({}));
        let Some(extra) = extra.as_object_mut() else {
            return;
        };
        for (url, history) in by_url {
            let Some(latest) = history.back() else {
                continue;
            };
            let slot = extra
                .entry(url.clone())
                .or_insert_with(|| json!({ "alive": latest.delay > 0, "history": [] }));
            let empty = slot
                .get("history")
                .and_then(|h| h.as_array())
                .is_none_or(|a| a.is_empty());
            if empty && let Some(slot) = slot.as_object_mut() {
                slot.insert("history".into(), json!([latest.to_value()]));
                slot.insert("alive".into(), json!(latest.delay > 0));
            }
        }
    }

    /// 给 `/proxies` 响应里的所有节点补历史。
    pub fn fill_proxies_response(&self, response: &mut Value) {
        if let Some(map) = response.get_mut("proxies").and_then(|p| p.as_object_mut()) {
            for proxy in map.values_mut() {
                self.fill_proxy(proxy);
            }
        }
    }

    /// 给 provider 响应（`{ proxies: [...] }`）里的节点补历史。
    pub fn fill_provider(&self, provider: &mut Value) {
        if let Some(list) = provider.get_mut("proxies").and_then(|p| p.as_array_mut()) {
            for proxy in list {
                self.fill_proxy(proxy);
            }
        }
    }
}

static CACHE: Mutex<Option<DelayCache>> = Mutex::new(None);
/// 持久化文件路径（`init` 设置后才写盘）。
static PERSIST_PATH: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
/// 是否已排了一次延迟写盘。
static SAVE_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 测速后合并写盘的间隔。
const SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(5);
const FILE_NAME: &str = "delay-cache.json";

fn with_cache<T>(f: impl FnOnce(&mut DelayCache) -> T) -> T {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(DelayCache::default))
}

/// 解析持久化内容；损坏时返回空缓存（只是丢了历史，不影响使用）。
pub fn parse_persisted(bytes: &[u8]) -> DelayCache {
    serde_json::from_slice(bytes).unwrap_or_default()
}

/// 启动时调用：读回上次的测速结果，之后的测速会写回同一文件。
pub fn init(data_dir: &std::path::Path) {
    let path = data_dir.join(FILE_NAME);
    if let Ok(bytes) = std::fs::read(&path) {
        let loaded = parse_persisted(&bytes);
        let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(loaded);
    }
    *PERSIST_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

/// 排一次延迟写盘：5 秒内多次测速只写一次。
fn schedule_save() {
    if SAVE_PENDING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let Some(path) = PERSIST_PATH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        SAVE_PENDING.store(false, std::sync::atomic::Ordering::Release);
        return;
    };
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SAVE_DEBOUNCE).await;
        SAVE_PENDING.store(false, std::sync::atomic::Ordering::Release);
        let bytes = with_cache(|c| serde_json::to_vec(c).unwrap_or_default());
        if bytes.is_empty() {
            return;
        }
        if let Err(e) = crate::fsutil::atomic_write_async(path, bytes).await {
            log::warn!("Save delay cache failed: {e}");
        }
    });
}

/// 记录一次单节点测速结果（内核响应 `{"delay": n}`；失败/超时记 0）。
pub fn record_proxy_delay(proxy: &str, url: &str, result: &Result<Value, String>) {
    let delay = result
        .as_ref()
        .ok()
        .and_then(|v| v.get("delay"))
        .and_then(|d| d.as_u64())
        .unwrap_or(0);
    let entry = DelayEntry {
        time: chrono::Local::now().to_rfc3339(),
        delay,
    };
    with_cache(|c| c.record(proxy, url, entry));
    schedule_save();
}

/// 记录一次组测速结果（内核响应 `{"节点名": 延迟, ...}`，超时的节点不出现在结果里）。
pub fn record_group_delay(url: &str, result: &Result<Value, String>) {
    let Ok(Value::Object(map)) = result else {
        return;
    };
    let time = chrono::Local::now().to_rfc3339();
    with_cache(|c| {
        for (name, delay) in map {
            if let Some(delay) = delay.as_u64() {
                c.record(
                    name,
                    url,
                    DelayEntry {
                        time: time.clone(),
                        delay,
                    },
                );
            }
        }
    });
    schedule_save();
}

/// 读一批节点的最近历史（`get_delay_history` 命令）。
pub fn get_history(names: &[String]) -> HashMap<String, Vec<DelayEntry>> {
    with_cache(|c| {
        names
            .iter()
            .map(|name| (name.clone(), c.history_of(name)))
            .collect()
    })
}

/// `getDelayHistory` channel：返回 `{ name: [{time, delay}, ...] }`。
#[tauri::command]
pub fn get_delay_history(names: Vec<String>) -> Value {
    let history = get_history(&names);
    json!(history)
}

pub fn fill_proxies_response(response: &mut Value) {
    with_cache(|c| c.fill_proxies_response(response));
}

pub fn fill_provider(provider: &mut Value) {
    with_cache(|c| c.fill_provider(provider));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: &str, delay: u64) -> DelayEntry {
        DelayEntry {
            time: time.into(),
            delay,
        }
    }

    #[test]
    fn persisted_cache_round_trips_and_tolerates_garbage() {
        let mut cache = DelayCache::default();
        cache.record("JP1", "https://a", entry("2026-12-03T10:00:00+08:00", 120));
        let bytes = serde_json::to_vec(&cache).unwrap();
        let loaded = parse_persisted(&bytes);
        assert_eq!(loaded.history_of("JP1"), cache.history_of("JP1"));
        // 文件损坏：返回空缓存而不是报错
        assert!(parse_persisted(b"{not json").history_of("JP1").is_empty());
    }

    #[test]
    fn fills_history_after_core_restart() {
        // 内核重启后节点 history 为空：用缓存补回最近一次结果
        let mut cache = DelayCache::default();
        cache.record("JP1", "https://a", entry("2026-12-03T10:00:00+08:00", 120));
        cache.record("JP1", "https://b", entry("2026-12-03T11:00:00+08:00", 80));

        let mut proxy = json!({ "name": "JP1", "history": [], "extra": {} });
        cache.fill_proxy(&mut proxy);

        assert_eq!(proxy["history"][0]["delay"], 80);
        assert_eq!(proxy["extra"]["https://a"]["history"][0]["delay"], 120);
        assert_eq!(proxy["extra"]["https://b"]["history"][0]["delay"], 80);
        assert_eq!(proxy["extra"]["https://a"]["alive"], true);
    }

    #[test]
    fn keeps_history_reported_by_core() {
        // 内核已有更新的测速结果时不覆盖
        let mut cache = DelayCache::default();
        cache.record("JP1", "https://a", entry("2026-12-03T10:00:00+08:00", 120));

        let core_history = json!([{ "time": "2026-12-03T12:00:00+08:00", "delay": 50 }]);
        let mut proxy = json!({
            "name": "JP1",
            "history": core_history,
            "extra": { "https://a": { "alive": true, "history": core_history } }
        });
        cache.fill_proxy(&mut proxy);

        assert_eq!(proxy["history"], core_history);
        assert_eq!(proxy["extra"]["https://a"]["history"], core_history);
    }

    #[test]
    fn timeout_is_kept_as_zero_and_not_alive() {
        let mut cache = DelayCache::default();
        cache.record("US1", "https://a", entry("t", 0));
        let mut proxy = json!({ "name": "US1", "history": [] });
        cache.fill_proxy(&mut proxy);
        assert_eq!(proxy["history"][0]["delay"], 0);
        assert_eq!(proxy["extra"]["https://a"]["alive"], false);
    }

    #[test]
    fn unknown_proxy_is_untouched() {
        let cache = DelayCache::default();
        let mut proxy = json!({ "name": "X", "history": [] });
        cache.fill_proxy(&mut proxy);
        assert_eq!(proxy, json!({ "name": "X", "history": [] }));
    }

    #[test]
    fn fills_proxies_response_and_provider() {
        let mut cache = DelayCache::default();
        cache.record("JP1", "u", entry("t", 10));
        let mut resp = json!({ "proxies": { "JP1": { "name": "JP1", "history": [] } } });
        cache.fill_proxies_response(&mut resp);
        assert_eq!(resp["proxies"]["JP1"]["history"][0]["delay"], 10);

        let mut provider = json!({ "proxies": [{ "name": "JP1", "history": [] }] });
        cache.fill_provider(&mut provider);
        assert_eq!(provider["proxies"][0]["history"][0]["delay"], 10);
    }

    #[test]
    fn keeps_only_last_20_results_as_ring_buffer() {
        let mut cache = DelayCache::default();
        for i in 0..30 {
            cache.record("JP1", "u", entry(&format!("t{i:02}"), i));
        }
        let history = cache.history_of("JP1");
        assert_eq!(history.len(), 20);
        // 保留最新 20 条（t10..t29）
        assert_eq!(history.first().unwrap().time, "t10");
        assert_eq!(history.last().unwrap().time, "t29");
    }

    #[test]
    fn history_merges_urls_sorted_by_time() {
        let mut cache = DelayCache::default();
        cache.record("JP1", "u1", entry("t2", 200));
        cache.record("JP1", "u2", entry("t1", 100));
        cache.record("JP1", "u1", entry("t3", 300));
        let history = cache.history_of("JP1");
        let times: Vec<&str> = history.iter().map(|e| e.time.as_str()).collect();
        assert_eq!(times, vec!["t1", "t2", "t3"]);
    }
}

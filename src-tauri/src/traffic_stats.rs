//! 流量统计：在 Rust 里持续记录每条连接的增量流量，界面打不打开都记。
//!
//! 原先写入逻辑在旧主窗口的 `useTrafficLogger`（IndexedDB），主窗口不开就不记；
//! 托盘弹窗又只在打开时收连接流，所以统计从 2026-12-04 起实际上停了。
//!
//! 做法：
//! - 内核连接流（`/connections`，Rust 一直订阅着）每次推送都调用 [`on_connections`]；
//! - 按「分钟 × 设备 × 域名 × 出站 × 进程」聚合增量，写进按天分的 JSON Lines 文件
//!   `data/traffic/YYYY-MM-DD.jsonl`，每分钟落盘一次，保留 30 天；
//! - 查询由前端调用 [`query_traffic`] 取原始聚合行，再在前端做排行/趋势（逻辑复用旧版）。

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 保留天数，与旧版 `RETENTION_MS` 一致。
const RETENTION_DAYS: i64 = 30;
/// 聚合粒度：一分钟。旧版最小查询桶是 5 分钟，一分钟足够。
const BUCKET_MS: i64 = 60_000;

/// 一行聚合记录。字段名与前端 `DataUsageLog` 对齐，前端可以直接复用统计函数。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    pub timestamp: i64,
    #[serde(rename = "sourceIP")]
    pub source_ip: String,
    pub host: String,
    pub outbound: String,
    pub process: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Hash, PartialEq, Eq, Clone)]
struct Key {
    bucket: i64,
    source_ip: String,
    host: String,
    outbound: String,
    process: String,
}

#[derive(Default)]
struct State {
    enabled: bool,
    dir: Option<PathBuf>,
    /// 每条连接上次看到的累计字节，用来算增量。
    last: HashMap<String, (u64, u64)>,
    /// 内核累计总量；变小说明内核重启，增量基准要清掉。
    last_totals: (u64, u64),
    /// 记录开始的时间：开始前就存在的连接只记之后的增量（与旧版一致）。
    enabled_at_ms: i64,
    /// 尚未落盘的聚合。
    pending: HashMap<Key, (u64, u64)>,
    /// 上次落盘的分钟桶。
    last_flush_bucket: i64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

/// 启动时调用：指定数据目录，并按配置决定是否记录。
pub fn init(data_dir: &Path, enabled: bool) {
    let dir = data_dir.join("traffic");
    with_state(|s| {
        s.dir = Some(dir);
        set_enabled_locked(s, enabled);
    });
    cleanup_old_files();
}

/// 配置里 `enableTrafficLogger` 变化时调用。
pub fn set_enabled(enabled: bool) {
    let flush = with_state(|s| {
        let was = s.enabled;
        set_enabled_locked(s, enabled);
        was && !enabled
    });
    if flush {
        flush_now();
    }
}

fn set_enabled_locked(s: &mut State, enabled: bool) {
    if s.enabled == enabled {
        return;
    }
    s.enabled = enabled;
    s.last.clear();
    s.last_totals = (0, 0);
    s.enabled_at_ms = now_ms();
}

/// 连接流每次推送调用。只做内存累加；跨分钟时把上一分钟落盘。
pub fn on_connections(info: &Value) {
    let rows_to_write = with_state(|s| {
        if !s.enabled {
            return None;
        }
        let now = now_ms();
        accumulate(s, info, now);
        let bucket = now - now.rem_euclid(BUCKET_MS);
        if s.last_flush_bucket == 0 {
            s.last_flush_bucket = bucket;
        }
        if bucket > s.last_flush_bucket {
            s.last_flush_bucket = bucket;
            // 只把已经结束的分钟落盘，当前分钟继续累加
            Some(take_finished(s, bucket))
        } else {
            None
        }
    });
    if let Some((dir, rows)) = rows_to_write.flatten() {
        write_rows(&dir, rows);
    }
}

/// 把一次推送里每条连接的增量累加进待落盘的聚合（纯计算，便于测试）。
fn accumulate(s: &mut State, info: &Value, now: i64) {
    let up_total = info.get("uploadTotal").and_then(Value::as_u64).unwrap_or(0);
    let down_total = info
        .get("downloadTotal")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if up_total < s.last_totals.0 || down_total < s.last_totals.1 {
        // 内核重启：累计值归零，旧基准作废
        s.last.clear();
    }
    s.last_totals = (up_total, down_total);

    let Some(conns) = info.get("connections").and_then(Value::as_array) else {
        s.last.clear();
        return;
    };
    let bucket = now - now.rem_euclid(BUCKET_MS);
    let mut seen = std::collections::HashSet::with_capacity(conns.len());
    for conn in conns {
        let Some(id) = conn.get("id").and_then(Value::as_str) else {
            continue;
        };
        seen.insert(id.to_string());
        let up = conn.get("upload").and_then(Value::as_u64).unwrap_or(0);
        let down = conn.get("download").and_then(Value::as_u64).unwrap_or(0);
        let (du, dd) = match s.last.get(id) {
            Some(&(lu, ld)) => (up.saturating_sub(lu), down.saturating_sub(ld)),
            None => {
                // 第一次见到：记录开始后新建的连接才计入初始字节
                let started = conn
                    .get("start")
                    .and_then(Value::as_str)
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|t| t.timestamp_millis());
                if started.is_some_and(|t| t >= s.enabled_at_ms) {
                    (up, down)
                } else {
                    (0, 0)
                }
            }
        };
        s.last.insert(id.to_string(), (up, down));
        if du == 0 && dd == 0 {
            continue;
        }
        let meta = conn.get("metadata");
        let field = |k: &str| {
            meta.and_then(|m| m.get(k))
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        let key = Key {
            bucket,
            source_ip: field("sourceIP").unwrap_or_else(|| "Inner".into()),
            host: field("host")
                .or_else(|| field("destinationIP"))
                .unwrap_or_else(|| "Unknown".into()),
            outbound: conn
                .get("chains")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(Value::as_str)
                .unwrap_or("DIRECT")
                .to_string(),
            process: field("process").unwrap_or_else(|| "Unknown".into()),
        };
        let e = s.pending.entry(key).or_insert((0, 0));
        e.0 += du;
        e.1 += dd;
    }
    s.last.retain(|id, _| seen.contains(id));
}

/// 取出所有早于 `current_bucket` 的聚合（当前分钟留着继续累加）。
fn take_finished(s: &mut State, current_bucket: i64) -> Option<(PathBuf, Vec<UsageRow>)> {
    let dir = s.dir.clone()?;
    let mut rows = Vec::new();
    s.pending.retain(|k, v| {
        if k.bucket < current_bucket {
            rows.push(to_row(k, *v));
            false
        } else {
            true
        }
    });
    if rows.is_empty() {
        None
    } else {
        Some((dir, rows))
    }
}

fn to_row(k: &Key, v: (u64, u64)) -> UsageRow {
    UsageRow {
        timestamp: k.bucket,
        source_ip: k.source_ip.clone(),
        host: k.host.clone(),
        outbound: k.outbound.clone(),
        process: k.process.clone(),
        upload: v.0,
        download: v.1,
    }
}

/// 退出或关闭统计时调用：把所有未落盘的数据（包括当前分钟）写出去。
pub fn flush_now() {
    let taken = with_state(|s| {
        let dir = s.dir.clone()?;
        let rows: Vec<UsageRow> = s.pending.drain().map(|(k, v)| to_row(&k, v)).collect();
        if rows.is_empty() {
            None
        } else {
            Some((dir, rows))
        }
    });
    if let Some((dir, rows)) = taken {
        write_rows(&dir, rows);
    }
}

fn day_file(dir: &Path, ts_ms: i64) -> PathBuf {
    let date = Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|t| t.date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    dir.join(format!("{}.jsonl", date.format("%Y-%m-%d")))
}

/// 同步追加写；每分钟最多一次、几 KB，在连接流的读任务里执行可以接受，
/// 但为了不阻塞 tokio 线程，放到 blocking 线程池。
fn write_rows(dir: &Path, rows: Vec<UsageRow>) {
    let dir = dir.to_path_buf();
    let job = move || {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("Create traffic dir failed: {e}");
            return;
        }
        let mut by_file: HashMap<PathBuf, Vec<UsageRow>> = HashMap::new();
        for r in rows {
            by_file
                .entry(day_file(&dir, r.timestamp))
                .or_default()
                .push(r);
        }
        for (path, rows) in by_file {
            let res = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| {
                    let mut buf = Vec::with_capacity(rows.len() * 128);
                    for r in &rows {
                        if let Ok(line) = serde_json::to_vec(r) {
                            buf.extend_from_slice(&line);
                            buf.push(b'\n');
                        }
                    }
                    f.write_all(&buf)
                });
            if let Err(e) = res {
                log::warn!("Write traffic stats failed: {e}");
            }
        }
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        tauri::async_runtime::spawn_blocking(job);
    } else {
        job();
    }
}

/// 删除超过保留期的日文件。
fn cleanup_old_files() {
    let Some(dir) = with_state(|s| s.dir.clone()) else {
        return;
    };
    let cutoff = Local::now().date_naive() - chrono::Duration::days(RETENTION_DAYS);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".jsonl")) else {
            continue;
        };
        if let Ok(date) = NaiveDate::parse_from_str(stem, "%Y-%m-%d")
            && date < cutoff
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// 解析日文件内容；坏行跳过（只是丢一分钟数据）。
fn parse_rows(text: &str, start: i64, end: i64) -> Vec<UsageRow> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<UsageRow>(l).ok())
        .filter(|r| r.timestamp >= start && r.timestamp <= end)
        .collect()
}

/// 读出时间范围内的聚合行（含内存里还没落盘的部分）。
fn query_rows(dir: &Path, pending: Vec<UsageRow>, start: i64, end: i64) -> Vec<UsageRow> {
    let mut out = Vec::new();
    let (Some(first), Some(last)) = (
        Local.timestamp_millis_opt(start).single(),
        Local.timestamp_millis_opt(end).single(),
    ) else {
        return out;
    };
    let mut day = first.date_naive();
    let last_day = last.date_naive();
    while day <= last_day {
        let path = dir.join(format!("{}.jsonl", day.format("%Y-%m-%d")));
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.extend(parse_rows(&text, start, end));
        }
        match day.succ_opt() {
            Some(d) => day = d,
            None => break,
        }
    }
    out.extend(
        pending
            .into_iter()
            .filter(|r| r.timestamp >= start && r.timestamp <= end),
    );
    out
}

/// 查询流量统计原始聚合行（前端做排行和趋势）。
#[tauri::command]
pub async fn query_traffic(start: i64, end: i64) -> Result<Vec<UsageRow>, String> {
    let (dir, pending) = with_state(|s| {
        let pending: Vec<UsageRow> = s.pending.iter().map(|(k, v)| to_row(k, *v)).collect();
        (s.dir.clone(), pending)
    });
    let Some(dir) = dir else {
        return Ok(Vec::new());
    };
    tauri::async_runtime::spawn_blocking(move || query_rows(&dir, pending, start, end))
        .await
        .map_err(|e| e.to_string())
}

/// 清空全部统计。
#[tauri::command]
pub async fn clear_traffic() -> Result<(), String> {
    let dir = with_state(|s| {
        s.pending.clear();
        s.dir.clone()
    });
    let Some(dir) = dir else { return Ok(()) };
    tauri::async_runtime::spawn_blocking(move || {
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> State {
        State {
            enabled: true,
            enabled_at_ms: 1_000_000,
            ..State::default()
        }
    }

    fn conn(id: &str, up: u64, down: u64, start: &str) -> Value {
        json!({
            "id": id, "upload": up, "download": down, "start": start,
            "chains": ["🇯🇵 日本1", "🚀 节点选择"],
            "metadata": { "sourceIP": "192.168.1.2", "host": "example.com", "process": "Safari" }
        })
    }

    #[test]
    fn old_connections_only_count_new_bytes() {
        let mut s = state();
        // 记录开始前就存在的连接：首次看到不计
        let old = "1970-01-01T00:00:00Z";
        accumulate(
            &mut s,
            &json!({"connections": [conn("a", 500, 900, old)]}),
            120_000,
        );
        assert!(s.pending.is_empty());
        // 之后的增量才计
        accumulate(
            &mut s,
            &json!({"connections": [conn("a", 600, 1000, old)]}),
            120_500,
        );
        let v: Vec<_> = s.pending.values().copied().collect();
        assert_eq!(v, vec![(100, 100)]);
    }

    #[test]
    fn new_connections_count_initial_bytes() {
        let mut s = state();
        let new = "2099-01-01T00:00:00Z";
        accumulate(
            &mut s,
            &json!({"connections": [conn("b", 50, 70, new)]}),
            120_000,
        );
        let (k, v) = s
            .pending
            .iter()
            .next()
            .map(|(k, v)| (k.clone(), *v))
            .unwrap();
        assert_eq!(v, (50, 70));
        assert_eq!(k.outbound, "🇯🇵 日本1");
        assert_eq!(k.host, "example.com");
        assert_eq!(k.bucket, 120_000);
    }

    #[test]
    fn core_restart_resets_baseline() {
        let mut s = state();
        let new = "2099-01-01T00:00:00Z";
        accumulate(
            &mut s,
            &json!({"uploadTotal": 1000, "downloadTotal": 1000, "connections": [conn("c", 10, 10, new)]}),
            120_000,
        );
        s.pending.clear();
        // 总量变小 = 内核重启；同 id 的连接按新连接处理，不会算出负数
        accumulate(
            &mut s,
            &json!({"uploadTotal": 5, "downloadTotal": 5, "connections": [conn("c", 3, 4, new)]}),
            121_000,
        );
        let v: Vec<_> = s.pending.values().copied().collect();
        assert_eq!(v, vec![(3, 4)]);
    }

    #[test]
    fn finished_minutes_are_taken_current_kept() {
        let mut s = state();
        s.dir = Some(PathBuf::from("/tmp/none"));
        let new = "2099-01-01T00:00:00Z";
        accumulate(
            &mut s,
            &json!({"connections": [conn("d", 1, 1, new)]}),
            60_000,
        );
        accumulate(
            &mut s,
            &json!({"connections": [conn("e", 2, 2, new)]}),
            120_000,
        );
        let (_, rows) = take_finished(&mut s, 120_000).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].timestamp, 60_000);
        assert_eq!(s.pending.len(), 1);
    }

    #[test]
    fn missing_metadata_uses_defaults() {
        let mut s = state();
        let c = json!({"id": "x", "upload": 1, "download": 2, "start": "2099-01-01T00:00:00Z"});
        accumulate(&mut s, &json!({"connections": [c]}), 60_000);
        let k = s.pending.keys().next().unwrap();
        assert_eq!(
            (
                k.source_ip.as_str(),
                k.host.as_str(),
                k.outbound.as_str(),
                k.process.as_str()
            ),
            ("Inner", "Unknown", "DIRECT", "Unknown")
        );
    }

    #[test]
    fn row_json_matches_frontend_field_names() {
        let r = UsageRow {
            timestamp: 1,
            source_ip: "a".into(),
            host: "h".into(),
            outbound: "o".into(),
            process: "p".into(),
            upload: 2,
            download: 3,
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["sourceIP"], "a");
        assert_eq!(v["timestamp"], 1);
        assert_eq!(
            parse_rows(&serde_json::to_string(&r).unwrap(), 0, 10),
            vec![r]
        );
    }

    #[test]
    fn parse_skips_bad_lines_and_filters_range() {
        let ok = r#"{"timestamp":100,"sourceIP":"a","host":"h","outbound":"o","process":"p","upload":1,"download":1}"#;
        let late = r#"{"timestamp":900,"sourceIP":"a","host":"h","outbound":"o","process":"p","upload":1,"download":1}"#;
        let text = format!("{ok}\nnot json\n{late}\n");
        assert_eq!(parse_rows(&text, 0, 500).len(), 1);
    }

    #[test]
    fn query_reads_files_and_pending() {
        let dir = std::env::temp_dir().join(format!("cp-traffic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ts = Local::now().timestamp_millis();
        let row = UsageRow {
            timestamp: ts - 60_000,
            source_ip: "a".into(),
            host: "h".into(),
            outbound: "o".into(),
            process: "p".into(),
            upload: 1,
            download: 1,
        };
        std::fs::write(
            day_file(&dir, row.timestamp),
            format!("{}\n", serde_json::to_string(&row).unwrap()),
        )
        .unwrap();
        let pending = vec![UsageRow {
            timestamp: ts,
            ..row.clone()
        }];
        let out = query_rows(&dir, pending, ts - 3_600_000, ts + 1);
        assert_eq!(out.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

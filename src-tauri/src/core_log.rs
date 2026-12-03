//! 内核日志文件写入，语义对照 `src/main/utils/logFile.ts` 的
//! `createCoreLogWritableStream`（capped，按日期轮转）。

use std::path::{Path, PathBuf};

const MB: u64 = 1024 * 1024;
const DEFAULT_MAX_LOG_FILE_SIZE_MB: u64 = 10;
const MIN_MAX_LOG_FILE_SIZE_MB: u64 = 1;
const TRUNCATE_MARKER: &[u8] = b"\n[LOG] File truncated because size limit reached.\n";
const COMPACTION_RETAIN_RATIO: f64 = 0.5;

/// 数据目录下当日内核日志文件（`logs/core-YYYY-MM-DD.log`）。
pub fn core_log_path(data_dir: &Path) -> PathBuf {
    let now = chrono_now();
    data_dir.join("logs").join(format!("core-{now}.log"))
}

/// 当日日期（`YYYY-MM-DD`）。TS 用本地时区 `new Date()`；这里用 UTC 日期近似，
/// 仅用于日志文件轮转命名，不影响正确性。
fn chrono_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86400;
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 从 Unix 纪元天数换算 (年, 月, 日) 的简化版（Howard Hinnant 算法）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `normalizeMaxLogFileSizeMB`：非有限数回退默认，最小 1MB。
pub fn normalize_max_log_file_size_mb(value: f64) -> u64 {
    if !value.is_finite() {
        DEFAULT_MAX_LOG_FILE_SIZE_MB
    } else {
        MIN_MAX_LOG_FILE_SIZE_MB.max(value.floor() as u64)
    }
}

/// 全局日志大小上限（MB），可被前端设置覆盖。
static MAX_LOG_MB: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(DEFAULT_MAX_LOG_FILE_SIZE_MB);

/// 内核日志写入开关（对照 `logFile.ts` 的 `coreLogDisabled`）。
static CORE_LOG_DISABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_global_max_log_file_size_mb(value: f64) {
    MAX_LOG_MB.store(
        normalize_max_log_file_size_mb(value),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// `setCoreLogDisabled(value)`：用户开启 `mihomo.disableCoreLog` 后不再写入内核日志文件。
pub fn set_core_log_disabled(value: bool) {
    CORE_LOG_DISABLED.store(value, std::sync::atomic::Ordering::Relaxed);
}

fn core_log_disabled() -> bool {
    CORE_LOG_DISABLED.load(std::sync::atomic::Ordering::Relaxed)
}

fn max_bytes() -> u64 {
    MAX_LOG_MB.load(std::sync::atomic::Ordering::Relaxed) * MB
}

/// 把 bytes 追加到日志文件（带大小上限 + 压缩），与 `appendToFileWithLimit` 一致。
/// 当 `disableCoreLog` 开启时跳过写入。
pub async fn append_core_log(path: PathBuf, data: &[u8]) {
    if core_log_disabled() {
        return;
    }
    append_to_file_with_limit(path, data, max_bytes()).await;
}

async fn append_to_file_with_limit(path: PathBuf, data: &[u8], max_bytes: u64) {
    if data.is_empty() {
        return;
    }
    let data = data.to_vec();
    // 同步文件 IO 放到阻塞线程池
    tokio::task::spawn_blocking(move || {
        let _ = append_to_file_with_limit_sync(&path, &data, max_bytes);
    })
    .await
    .ok();
}

fn append_to_file_with_limit_sync(path: &Path, data: &[u8], max_bytes: u64) -> std::io::Result<()> {
    use std::io::Write;
    if max_bytes == 0 {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        f.write_all(data)?;
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    if data.len() as u64 >= max_bytes {
        let sliced = &data[data.len().saturating_sub(max_bytes as usize)..];
        std::fs::write(path, sliced)?;
        return Ok(());
    }

    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size + data.len() as u64 <= max_bytes {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        f.write_all(data)?;
        return Ok(());
    }

    // 触顶后只保留约 maxBytes * 0.5 的最近内容
    let retain_budget = (max_bytes as f64 * COMPACTION_RETAIN_RATIO) as u64;
    let keep_bytes = retain_budget
        .saturating_sub(data.len() as u64)
        .saturating_sub(TRUNCATE_MARKER.len() as u64);
    let tail = read_tail(path, keep_bytes as usize);
    let mut rewritten = Vec::new();
    rewritten.extend_from_slice(&tail);
    rewritten.extend_from_slice(TRUNCATE_MARKER);
    rewritten.extend_from_slice(data);
    if rewritten.len() as u64 > max_bytes {
        let start = rewritten.len() - max_bytes as usize;
        rewritten = rewritten[start..].to_vec();
    }
    std::fs::write(path, rewritten)?;
    Ok(())
}

fn read_tail(path: &Path, bytes: usize) -> Vec<u8> {
    use std::io::Read;
    if bytes == 0 {
        return Vec::new();
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = f.metadata() else {
        return Vec::new();
    };
    let read_size = bytes.min(meta.len() as usize);
    if read_size == 0 {
        return Vec::new();
    }
    use std::io::Seek;
    let Ok(_) = f.seek(std::io::SeekFrom::Start(meta.len() - read_size as u64)) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; read_size];
    let _ = f.read_exact(&mut buf);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn civil_from_days_roundtrip() {
        // 1970-01-01 => 1970,1,1
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn normalize_matches_ts() {
        assert_eq!(normalize_max_log_file_size_mb(10.0), 10);
        assert_eq!(normalize_max_log_file_size_mb(0.0), 1);
        assert_eq!(normalize_max_log_file_size_mb(-5.0), 1);
        assert_eq!(normalize_max_log_file_size_mb(3.9), 3);
        assert_eq!(normalize_max_log_file_size_mb(f64::NAN), 10);
    }

    #[tokio::test]
    async fn core_log_disabled_skips_writing() {
        // m1-04：disableCoreLog 开启后 append_core_log 不应写任何字节。
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("core.log");

        set_core_log_disabled(false);
        append_core_log(path.clone(), b"hello").await;
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");

        set_core_log_disabled(true);
        append_core_log(path.clone(), b"more").await;
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");

        set_core_log_disabled(false);
    }
}

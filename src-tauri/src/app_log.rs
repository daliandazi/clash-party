//! 应用自身日志写文件：`data/logs/app-YYYY-MM-DD.log`。
//!
//! 之前只用 env_logger 输出到终端，打包后的 app 没有终端，`log::warn!` 等全部丢失，
//! 排查问题时只能看内核日志。这里把 info 及以上级别写到文件（同时仍输出到 stderr），
//! 单文件超过 10 MB 时清空重写，只保留最近 7 天。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const KEEP_DAYS: i64 = 7;

struct FileLogger {
    dir: PathBuf,
    state: Mutex<Option<(String, std::fs::File)>>,
}

/// 日志行格式：`2026-12-04 14:30:01.123 WARN  [core_manager] message`
pub fn format_line(time: &str, level: log::Level, target: &str, msg: &str) -> String {
    let module = target.rsplit("::").next().unwrap_or(target);
    format!("{time} {:<5} [{module}] {msg}\n", level.as_str())
}

impl FileLogger {
    fn write_line(&self, line: &str, date: &str) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let need_open = guard.as_ref().is_none_or(|(d, _)| d != date);
        if need_open {
            let path = self.dir.join(format!("app-{date}.log"));
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path);
            *guard = file.ok().map(|f| (date.to_string(), f));
        }
        if let Some((_, f)) = guard.as_mut() {
            if f.metadata().map(|m| m.len()).unwrap_or(0) > MAX_FILE_BYTES {
                let _ = f.set_len(0);
            }
            let _ = f.write_all(line.as_bytes());
        }
    }
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info && !is_noisy_target(metadata.target())
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let now = chrono::Local::now();
        let line = format_line(
            &now.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
            record.level(),
            record.target(),
            &record.args().to_string(),
        );
        eprint!("{line}");
        self.write_line(&line, &now.format("%Y-%m-%d").to_string());
    }

    fn flush(&self) {
        if let Some((_, f)) = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = f.flush();
        }
    }
}

/// 第三方库的高频日志不写文件。
fn is_noisy_target(target: &str) -> bool {
    [
        "tao",
        "wry",
        "hyper",
        "reqwest",
        "rustls",
        "tungstenite",
        "tokio_tungstenite",
    ]
    .iter()
    .any(|p| target == *p || target.starts_with(&format!("{p}::")))
}

/// 删除超过 KEEP_DAYS 天的 app 日志。
fn cleanup_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let cutoff = chrono::Local::now().date_naive() - chrono::Duration::days(KEEP_DAYS);
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(date) = name
            .strip_prefix("app-")
            .and_then(|s| s.strip_suffix(".log"))
        else {
            continue;
        };
        if let Ok(d) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
            && d < cutoff
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// 在 setup 里拿到数据目录后调用。重复调用无效果。
pub fn init(data_dir: &Path) {
    let dir = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    cleanup_old(&dir);
    let logger = Box::new(FileLogger {
        dir,
        state: Mutex::new(None),
    });
    if log::set_boxed_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
        log::info!(
            "Clash Party {} started (pid {})",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_line_with_short_module() {
        let line = format_line(
            "2026-12-04 14:30:01.123",
            log::Level::Warn,
            "clash_party_lib::core_manager",
            "restarting core",
        );
        assert_eq!(
            line,
            "2026-12-04 14:30:01.123 WARN  [core_manager] restarting core\n"
        );
    }

    #[test]
    fn filters_noisy_targets() {
        assert!(is_noisy_target("hyper::proto"));
        assert!(is_noisy_target("tao"));
        assert!(!is_noisy_target("clash_party_lib::network_watch"));
    }
}

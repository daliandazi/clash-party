//! 内核转发健康检查：内核进程在、接口也响应，但流量转发不动了（「假活」）时自动恢复。
//!
//! 每 2 分钟通过内核的 DIRECT 出站访问一次测试地址：
//! - 通：正常，什么都不做；
//! - 不通：再在内核外直接访问一次，区分「网络本身断了」和「内核卡住」：
//!   - 内核外也不通 → 网络问题，不重启（重启也没用）；
//!   - 内核外通、内核里不通 → 内核转发卡住，记一次失败；
//! - 连续 3 次判定为内核卡住才重启内核，10 分钟内最多一次。
//!
//! 每次异常和恢复都写日志（`data/logs/app-日期.log`），方便事后看原因。
//! 只用 DIRECT 出站，不消耗节点流量；内核在重启 / 未就绪时跳过。

use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(120);
/// 内核启动后多久开始检查。
const WARMUP_SECS: u64 = 60;
const PROBE_URL: &str = "https://www.gstatic.com/generate_204";
/// 内核外直连探测用的国内地址（更能代表「本机网络通不通」）。
const DIRECT_PROBE_URL: &str = "https://www.baidu.com";
const PROBE_TIMEOUT_MS: u64 = 5000;
const FAILURES_BEFORE_RESTART: u32 = 3;
const RESTART_COOLDOWN: Duration = Duration::from_secs(600);

/// 一次检查的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 内核转发正常。
    Healthy,
    /// 本机网络本身不通，与内核无关。
    NetworkDown,
    /// 网络通、内核转发不通。
    CoreStuck,
}

/// 由两次探测结果得出结论。
pub fn judge(via_core_ok: bool, outside_core_ok: bool) -> Verdict {
    match (via_core_ok, outside_core_ok) {
        (true, _) => Verdict::Healthy,
        (false, false) => Verdict::NetworkDown,
        (false, true) => Verdict::CoreStuck,
    }
}

/// 连续失败计数 + 是否该重启。
#[derive(Debug, Default)]
pub struct Tracker {
    pub failures: u32,
    pub last_restart: Option<Instant>,
}

impl Tracker {
    /// 记录一次结论，返回是否应该现在重启内核。
    pub fn record(&mut self, verdict: Verdict, now: Instant) -> bool {
        match verdict {
            Verdict::Healthy | Verdict::NetworkDown => {
                self.failures = 0;
                false
            }
            Verdict::CoreStuck => {
                self.failures += 1;
                if self.failures < FAILURES_BEFORE_RESTART {
                    return false;
                }
                if self
                    .last_restart
                    .is_some_and(|t| now.saturating_duration_since(t) < RESTART_COOLDOWN)
                {
                    return false;
                }
                self.failures = 0;
                self.last_restart = Some(now);
                true
            }
        }
    }
}

async fn probe_via_core() -> bool {
    match crate::mihomo_api::probe_direct_delay(PROBE_URL, PROBE_TIMEOUT_MS).await {
        Ok(v) => v
            .get("delay")
            .and_then(|d| d.as_u64())
            .is_some_and(|d| d > 0),
        Err(_) => false,
    }
}

/// 不经过内核直接访问（no_proxy；TUN 开着时流量仍会被 TUN 接管，此时结果偏保守：
/// 内核坏了这里也不通，判为网络问题而不重启，宁可少重启也不误重启）。
async fn probe_outside_core() -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(PROBE_TIMEOUT_MS))
        .build()
    else {
        return false;
    };
    client.head(DIRECT_PROBE_URL).send().await.is_ok()
}

/// 在 setup 里调用一次。
pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tracker = Tracker::default();
        loop {
            tokio::time::sleep(INTERVAL).await;
            if !crate::core_manager::has_core_process()
                || crate::core_manager::core_uptime_secs().is_none_or(|s| s < WARMUP_SECS)
            {
                continue;
            }
            let via_core = probe_via_core().await;
            let verdict = if via_core {
                Verdict::Healthy
            } else {
                judge(false, probe_outside_core().await)
            };
            // 托盘出错表情：内核卡住 / 网络断了显示红眼，恢复后换回
            crate::tray::set_core_error(&app, verdict != Verdict::Healthy);
            match verdict {
                Verdict::Healthy => {
                    if tracker.failures > 0 {
                        log::info!(
                            "Core forwarding recovered after {} failed checks",
                            tracker.failures
                        );
                    }
                }
                Verdict::NetworkDown => {
                    log::warn!(
                        "Health check: network unreachable (outside core too), not restarting core"
                    );
                }
                Verdict::CoreStuck => {
                    log::warn!(
                        "Health check: core forwarding failed while network is up ({}/{})",
                        tracker.failures + 1,
                        FAILURES_BEFORE_RESTART
                    );
                }
            }
            if tracker.record(verdict, Instant::now()) {
                log::error!(
                    "Core forwarding stuck for {FAILURES_BEFORE_RESTART} checks, restarting core"
                );
                match crate::core_manager::restart_core(app.clone(), false).await {
                    Ok(()) => log::info!("Core restarted by health check"),
                    Err(e) => log::error!("Health check restart failed: {e}"),
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn judges_by_both_probes() {
        assert_eq!(judge(true, false), Verdict::Healthy);
        assert_eq!(judge(false, false), Verdict::NetworkDown);
        assert_eq!(judge(false, true), Verdict::CoreStuck);
    }

    #[test]
    fn restarts_only_after_consecutive_failures_and_respects_cooldown() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(!t.record(Verdict::CoreStuck, now));
        assert!(!t.record(Verdict::CoreStuck, now));
        assert!(t.record(Verdict::CoreStuck, now)); // 第 3 次重启
        // 冷却期内即使再连续失败也不重启
        for _ in 0..5 {
            assert!(!t.record(Verdict::CoreStuck, now + Duration::from_secs(60)));
        }
        // 冷却期后可以再重启
        t.failures = 0;
        let later = now + RESTART_COOLDOWN + Duration::from_secs(1);
        assert!(!t.record(Verdict::CoreStuck, later));
        assert!(!t.record(Verdict::CoreStuck, later));
        assert!(t.record(Verdict::CoreStuck, later));
    }

    #[test]
    fn network_down_or_healthy_resets_counter() {
        let mut t = Tracker::default();
        let now = Instant::now();
        t.record(Verdict::CoreStuck, now);
        t.record(Verdict::CoreStuck, now);
        t.record(Verdict::NetworkDown, now);
        assert_eq!(t.failures, 0);
        t.record(Verdict::CoreStuck, now);
        t.record(Verdict::Healthy, now);
        assert_eq!(t.failures, 0);
    }
}

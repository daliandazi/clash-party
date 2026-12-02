//! 插件退避计算，语义对照 `src/main/resolve/plugin/backoff.ts`。

pub const FIVE_MIN_MS: i64 = 5 * 60 * 1000;
pub const ONE_DAY_MS: i64 = 24 * 60 * 60 * 1000;

pub struct BackoffResult {
    #[allow(dead_code)] // 与 TS `failureCount` 对齐，供 API 完备性（当前只用 next_retry_at）
    pub failure_count: u32,
    pub next_retry_at: i64,
}

/// `computeBackoff`：5m * 2^failureCount（上限 24h）+ 至多 30% 抖动。
/// `rand` 是为测试注入的 [0,1] 抖动因子，语义与 TS 的 `Math.random()` 一致。
pub fn compute_backoff(failure_count: u32, now: i64, rand: f64) -> BackoffResult {
    let shift = failure_count.min(63);
    let pow = (1i64.checked_shl(shift)).unwrap_or(i64::MAX);
    let base = (FIVE_MIN_MS.saturating_mul(pow)).min(ONE_DAY_MS);
    let jitter = (base as f64 * 0.3 * rand) as i64;
    BackoffResult {
        failure_count,
        next_retry_at: now + base + jitter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_5m_times_2_pow_failure_count_with_zero_jitter() {
        assert_eq!(
            compute_backoff(0, 1000, 0.0).next_retry_at,
            1000 + FIVE_MIN_MS
        );
        assert_eq!(compute_backoff(2, 0, 0.0).next_retry_at, FIVE_MIN_MS * 4);
    }

    #[test]
    fn caps_base_at_24h() {
        assert_eq!(compute_backoff(20, 0, 0.0).next_retry_at, ONE_DAY_MS);
    }

    #[test]
    fn adds_up_to_30pct_jitter() {
        let got = compute_backoff(0, 0, 1.0).next_retry_at;
        assert_eq!(got, FIVE_MIN_MS + (FIVE_MIN_MS as f64 * 0.3) as i64);
    }
}

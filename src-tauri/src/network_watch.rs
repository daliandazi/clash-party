//! 网络切换后的内核恢复。
//!
//! 现象：开着 TUN 切换 Wi-Fi / 断网重连后，内核 `auto-detect-interface` 仍绑着旧网卡，
//! 所有出站报 `interface not found`，必须重启 app 才恢复（日志里一次连续失败 2.7 万次）。
//!
//! 做法：每 3 秒取一次「默认路由网卡 + 本机地址」指纹；指纹变化且稳定 3 秒后：
//! 1. 先确认 TUN 还在（不在就关再开，见 `core_manager::ensure_tun_healthy`）；
//! 2. 用内核测一次直连，不通就重启内核（60 秒内最多一次），重启后再确认一次 TUN；
//! 3. 通了就关闭旧连接，让应用立刻用新网络重连。
//!
//! 另外每 30 秒巡检一次 TUN（一次本地 socket GET，开销可忽略），兜住其他原因导致的 TUN 丢失。
//! 只读系统状态，不改系统代理 / DNS。

use std::time::{Duration, Instant};

use tokio::process::Command;

const POLL: Duration = Duration::from_secs(3);
/// 网络切换后等待 DHCP / 路由稳定。
const SETTLE: Duration = Duration::from_secs(3);
/// 两次因网络变化重启内核的最小间隔。
const RESTART_COOLDOWN: Duration = Duration::from_secs(60);
/// 探测用的直连地址（内核 DIRECT 出站，走新网卡）。
const PROBE_URL: &str = "https://www.gstatic.com/generate_204";
const PROBE_TIMEOUT_MS: u64 = 4000;
/// TUN 巡检间隔（以轮询次数计：10 × 3 秒 = 30 秒）。
const TUN_CHECK_EVERY: u32 = 10;

/// 网络指纹：默认路由网卡 + 该网卡的 IPv4 地址（排序后拼接）。没有默认路由时为空。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fingerprint {
    pub iface: String,
    pub addrs: Vec<String>,
}

impl Fingerprint {
    pub fn is_offline(&self) -> bool {
        self.iface.is_empty()
    }
}

/// 从 `route -n get default` 的输出取默认网卡。TUN 开启时默认路由会指向 utun，
/// 这里只关心物理出口，所以跳过 utun（内核自己的 TUN 网卡）。
pub fn parse_default_iface(route_output: &str) -> Option<String> {
    route_output
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("interface:")
                .map(|s| s.trim().to_string())
        })
        .filter(|s| !s.is_empty())
}

/// `netstat -rn -f inet` 里找第一条非 utun 的 default 路由网卡（TUN 接管默认路由时用）。
pub fn parse_physical_default_iface(netstat_output: &str) -> Option<String> {
    netstat_output.lines().find_map(|l| {
        let cols: Vec<&str> = l.split_whitespace().collect();
        if cols.first() != Some(&"default") {
            return None;
        }
        let iface = cols.get(3).or_else(|| cols.last())?;
        if iface.starts_with("utun") || iface.starts_with("lo") {
            return None;
        }
        Some((*iface).to_string())
    })
}

/// 判断这次指纹变化是否需要处理：从离线恢复、换了网卡、或同一网卡换了地址（换 Wi-Fi）。
/// 断网（变成离线）本身不处理，等恢复时再处理。
pub fn is_meaningful_change(prev: &Fingerprint, next: &Fingerprint) -> bool {
    if next.is_offline() || prev == next {
        return false;
    }
    true
}

/// 是否重启内核：探测失败且距上次因网络变化重启超过冷却时间。
pub fn should_restart(probe_ok: bool, last_restart: Option<Instant>, now: Instant) -> bool {
    if probe_ok {
        return false;
    }
    match last_restart {
        Some(t) => now.saturating_duration_since(t) >= RESTART_COOLDOWN,
        None => true,
    }
}

#[cfg(target_os = "macos")]
async fn current_fingerprint() -> Fingerprint {
    let route = Command::new("route")
        .args(["-n", "get", "default"])
        .output()
        .await
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut iface = parse_default_iface(&route).unwrap_or_default();
    if iface.starts_with("utun") {
        let netstat = Command::new("netstat")
            .args(["-rn", "-f", "inet"])
            .output()
            .await
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        iface = parse_physical_default_iface(&netstat).unwrap_or_default();
    }
    fingerprint_for(iface)
}

#[cfg(not(target_os = "macos"))]
async fn current_fingerprint() -> Fingerprint {
    // 其他平台：用第一个非回环、非 TUN 的 IPv4 网卡近似默认出口
    let iface = if_addrs::get_if_addrs()
        .ok()
        .and_then(|list| {
            list.into_iter()
                .find(|i| {
                    !i.is_loopback() && i.ip().is_ipv4() && !i.name.to_lowercase().contains("tun")
                })
                .map(|i| i.name)
        })
        .unwrap_or_default();
    fingerprint_for(iface)
}

fn fingerprint_for(iface: String) -> Fingerprint {
    if iface.is_empty() {
        return Fingerprint::default();
    }
    let mut addrs: Vec<String> = if_addrs::get_if_addrs()
        .map(|list| {
            list.into_iter()
                .filter(|i| i.name == iface && i.ip().is_ipv4())
                .map(|i| i.ip().to_string())
                .collect()
        })
        .unwrap_or_default();
    addrs.sort();
    Fingerprint { iface, addrs }
}

/// 用内核测一次 DIRECT 出站；内核不在或请求失败都算不通。
async fn probe_direct() -> bool {
    if !crate::core_manager::has_core_process() {
        return false;
    }
    match crate::mihomo_api::probe_direct_delay(PROBE_URL, PROBE_TIMEOUT_MS).await {
        Ok(v) => v
            .get("delay")
            .and_then(|d| d.as_u64())
            .is_some_and(|d| d > 0),
        Err(_) => false,
    }
}

async fn handle_change(app: &tauri::AppHandle, last_restart: &mut Option<Instant>) {
    if !crate::core_manager::has_core_process() {
        return;
    }
    crate::core_manager::ensure_tun_healthy(app).await;
    let ok = probe_direct().await;
    if should_restart(ok, *last_restart, Instant::now()) {
        log::warn!("Network changed and core cannot reach outside, restarting core");
        *last_restart = Some(Instant::now());
        if let Err(e) = crate::core_manager::restart_core(app.clone(), false).await {
            log::error!("Restart core after network change failed: {e}");
        }
        crate::core_manager::ensure_tun_healthy(app).await;
    } else if ok {
        // 内核本身没问题：关掉切网前建立的连接，应用会马上用新网络重连
        log::info!("Network changed, core reachable; closing stale connections");
        let _ = crate::mihomo_api::mihomo_close_all_connections().await;
    }
}

/// 在 setup 里调用一次。
pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut current = current_fingerprint().await;
        let mut last_restart: Option<Instant> = None;
        let mut ticks: u32 = 0;
        loop {
            tokio::time::sleep(POLL).await;
            ticks = ticks.wrapping_add(1);
            if ticks.is_multiple_of(TUN_CHECK_EVERY)
                && crate::core_manager::has_core_process()
                && crate::core_manager::core_uptime_secs().is_some_and(|s| s >= 10)
            {
                crate::core_manager::ensure_tun_healthy(&app).await;
            }
            let next = current_fingerprint().await;
            if !is_meaningful_change(&current, &next) {
                if next.is_offline() && !current.is_offline() {
                    log::info!("Network offline");
                    current = next;
                }
                continue;
            }
            // 等网络稳定后再确认一次，避免 DHCP 中间状态触发
            tokio::time::sleep(SETTLE).await;
            let settled = current_fingerprint().await;
            if settled.is_offline() {
                current = settled;
                continue;
            }
            log::info!(
                "Network changed: {}{:?} -> {}{:?}",
                current.iface,
                current.addrs,
                settled.iface,
                settled.addrs
            );
            current = settled;
            handle_change(&app, &mut last_restart).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(iface: &str, addrs: &[&str]) -> Fingerprint {
        Fingerprint {
            iface: iface.into(),
            addrs: addrs.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn parses_route_output() {
        let out = "   route to: default\ndestination: default\n    gateway: 172.16.44.1\n  interface: en0\n      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>\n";
        assert_eq!(parse_default_iface(out).as_deref(), Some("en0"));
        assert_eq!(
            parse_default_iface("route: writing to routing socket: not in table"),
            None
        );
    }

    #[test]
    fn finds_physical_iface_when_tun_owns_default_route() {
        let out = "Routing tables\n\nInternet:\nDestination        Gateway            Flags               Netif Expire\ndefault            198.18.0.1         UGScg             utun1500\ndefault            172.16.44.1        UGScIg               en0\n127                127.0.0.1          UCS                  lo0\n";
        assert_eq!(parse_physical_default_iface(out).as_deref(), Some("en0"));
    }

    #[test]
    fn change_detection() {
        let wifi_a = fp("en0", &["172.16.44.10"]);
        let wifi_b = fp("en0", &["192.168.1.5"]);
        let eth = fp("en6", &["10.0.0.8"]);
        let offline = Fingerprint::default();
        assert!(!is_meaningful_change(&wifi_a, &wifi_a));
        // 换 Wi-Fi（同网卡换地址）
        assert!(is_meaningful_change(&wifi_a, &wifi_b));
        // 换到网线
        assert!(is_meaningful_change(&wifi_a, &eth));
        // 断网本身不处理
        assert!(!is_meaningful_change(&wifi_a, &offline));
        // 断网后恢复
        assert!(is_meaningful_change(&offline, &wifi_a));
    }

    #[test]
    fn restart_only_when_probe_fails_and_not_in_cooldown() {
        let now = Instant::now();
        assert!(!should_restart(true, None, now));
        assert!(should_restart(false, None, now));
        assert!(!should_restart(
            false,
            Some(now),
            now + Duration::from_secs(10)
        ));
        assert!(should_restart(
            false,
            Some(now),
            now + Duration::from_secs(61)
        ));
    }
}

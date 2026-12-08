//! 默认配置模板，逐字段对照 `src/main/utils/template.ts` 与 `src/shared/appConfig.ts`。

use serde_json::{Value, json};

pub const DEFAULT_CONTROL_DNS: bool = false;
pub const DEFAULT_CONTROL_SNIFF: bool = true;
#[allow(dead_code)] // 由 factory（后续层）消费 useNameserverPolicy 过滤
pub const DEFAULT_USE_NAMESERVER_POLICY: bool = false;

pub const MIHOMO_MIXED_PORT: u64 = 7890;
pub const MIHOMO_SOCKS_PORT: u64 = 7891;
pub const MIHOMO_HTTP_PORT: u64 = 7892;
pub const MIHOMO_REDIR_PORT: u64 = 0;
pub const MIHOMO_TPROXY_PORT: u64 = 0;

/// 与 `getDefaultMihomoTunDevice` 一致；平台字符串沿用 node 风格。
pub fn default_mihomo_tun_device(platform: &str) -> &'static str {
    if platform == "darwin" {
        "utun1500"
    } else {
        "Mihomo"
    }
}

fn tun_config(platform: &str) -> Value {
    json!({
        "enable": false,
        "stack": "mixed",
        "auto-route": true,
        "auto-redirect": false,
        "auto-detect-interface": true,
        "dns-hijack": ["any:53"],
        "route-exclude-address": [],
        "mtu": 1500,
        "device": default_mihomo_tun_device(platform),
    })
}

fn dns_config() -> Value {
    json!({
        "enable": true,
        "ipv6": false,
        "enhanced-mode": "fake-ip",
        "fake-ip-range": "198.18.0.1/16",
        "fake-ip-filter": ["*", "+.lan", "+.local", "time.*.com", "ntp.*.com", "+.market.xiaomi.com"],
        "use-hosts": false,
        "use-system-hosts": false,
        "respect-rules": false,
        // 引导 DNS 只用来解析 DoH 服务器域名；用明文 UDP，853 端口（DoT）常被运营商 / 公司网络封
        "default-nameserver": ["223.5.5.5", "119.29.29.29"],
        "nameserver": ["https://doh.pub/dns-query", "https://dns.alidns.com/dns-query"],
        "proxy-server-nameserver": ["https://doh.pub/dns-query", "https://dns.alidns.com/dns-query"],
        "direct-nameserver": [],
        "fallback": [],
        "fallback-filter": {
            "geoip": true,
            "geoip-code": "CN",
            "ipcidr": ["240.0.0.0/4", "0.0.0.0/32"],
            "domain": ["+.google.com", "+.facebook.com", "+.youtube.com"]
        }
    })
}

fn sniffer_config() -> Value {
    json!({
        "enable": true,
        "parse-pure-ip": true,
        "force-dns-mapping": true,
        "override-destination": false,
        "sniff": {
            "HTTP": { "ports": [80, 443], "override-destination": false },
            "TLS": { "ports": [443] }
        },
        "skip-domain": ["+.push.apple.com"],
        "skip-dst-address": [
            "91.105.192.0/23",
            "91.108.4.0/22",
            "91.108.8.0/21",
            "91.108.16.0/21",
            "91.108.56.0/22",
            "95.161.64.0/20",
            "149.154.160.0/20",
            "185.76.151.0/24",
            "2001:67c:4e8::/48",
            "2001:b28:f23c::/47",
            "2001:b28:f23f::/48",
            "2a0a:f280:203::/48"
        ]
    })
}

/// `template.ts` 的 `defaultConfig`。字段仅保留会影响运行时行为/配置往返的键；
/// 命名与 `IAppConfig` 完全一致（camelCase）。
pub fn default_config() -> Value {
    json!({
        "core": "mihomo",
        "enableSmartCore": false,
        "enableSmartOverride": true,
        "smartCoreUseLightGBM": false,
        "smartCoreCollectData": false,
        "smartCoreStrategy": "sticky-sessions",
        "silentStart": false,
        "appTheme": "system",
        "useWindowFrame": false,
        "proxyInTray": true,
        "showCurrentProxyInTray": false,
        "enableTrafficLogger": true,
        "trayProxyGroupStyle": "default",
        "disableTrayIconColor": false,
        "customTrayIcon": "",
        "customTrayIcons": {},
        "maxLogDays": 7,
        "maxLogFileSize": 10,
        "disableAppLog": false,
        "disableCoreLog": false,
        "proxyCols": "auto",
        "connectionDirection": "asc",
        "connectionOrderBy": "time",
        "autoQuitWithoutCore": false,
        "autoQuitWithoutCoreDelay": 60,
        "autoQuitWithoutCoreMode": "core",
        "proxyDisplayMode": "simple",
        "proxyDisplayOrder": "default",
        "autoCheckUpdate": true,
        "autoUpdateProfileOnStart": true,
        "silentUpdate": true,
        "autoCloseConnection": true,
        "subscriptionTimeout": 30000,
        "gistAgeEncrypt": false,
        "gistAgeRecipient": "",
        "gistAgeSecretKey": "",
        "networkLatencyTargets": [],
        "proxyAutoSwitch": {
            "enabled": false,
            "targetGroup": "",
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
                { "id": "us", "name": "美国", "patterns": ["US", "美国", "United States"], "enabled": true },
                { "id": "jp", "name": "日本", "patterns": ["JP", "日本", "Japan"], "enabled": true },
                { "id": "sg", "name": "新加坡", "patterns": ["SG", "新加坡", "Singapore"], "enabled": true },
                { "id": "hk", "name": "香港", "patterns": ["HK", "香港", "Hong Kong"], "enabled": true }
            ]
        },
        "runtimeDiagnostics": {
            "enabled": true,
            "intervalSec": 300,
            "logMemory": true,
            "logCoreState": true
        },
        "networkInfoCardOrder": ["ip", "topology", "latency"],
        "useNameserverPolicy": false,
        "controlDns": false,
        "controlSniff": true,
        "floatingWindowCompatMode": true,
        "disableHardwareAcceleration": false,
        "hideConnectionCardWave": false,
        "nameserverPolicy": {},
        "siderOrder": [
            "sysproxy", "tun", "profile", "proxy", "rule", "resource", "override",
            "connection", "mihomo", "dns", "sniff", "log", "network", "usage"
        ],
        "lastSelectedSiderCard": "proxy",
        "siderWidth": 250,
        "sysProxy": { "enable": false, "mode": "manual" },
        "triggerMainWindowBehavior": "show",
        "showMixedPort": 7890,
        "enableMixedPort": true,
        "showSocksPort": 7891,
        "enableSocksPort": true,
        "showHttpPort": 7892,
        "enableHttpPort": true,
        "showRedirPort": 0,
        "enableRedirPort": false,
        "showTproxyPort": 0,
        "enableTproxyPort": false,
        "testProfileOnStart": true,
        "coreStartupMode": "log",
        "useHotReloadProfile": false,
        "hotReloadProfileAutoCloseConnection": false
    })
}

/// `template.ts` 的 `defaultControledMihomoConfig`。
pub fn default_controled_mihomo_config(platform: &str) -> Value {
    json!({
        "external-controller": "",
        "external-ui": "",
        "external-ui-url": "https://github.com/Zephyruso/zashboard/releases/latest/download/dist.zip",
        "ipv6": true,
        "mode": "rule",
        "mixed-port": MIHOMO_MIXED_PORT,
        "socks-port": MIHOMO_SOCKS_PORT,
        "port": MIHOMO_HTTP_PORT,
        "redir-port": MIHOMO_REDIR_PORT,
        "tproxy-port": MIHOMO_TPROXY_PORT,
        "allow-lan": false,
        "unified-delay": true,
        "tcp-concurrent": false,
        "log-level": "info",
        "find-process-mode": "strict",
        "bind-address": "*",
        "lan-allowed-ips": ["0.0.0.0/0", "::/0"],
        "lan-disallowed-ips": [],
        "authentication": [],
        "skip-auth-prefixes": ["127.0.0.1/32", "::1/128"],
        "tun": tun_config(platform),
        "dns": dns_config(),
        "sniffer": sniffer_config(),
        "profile": {
            "store-selected": true,
            "store-fake-ip": true
        },
        "geo-auto-update": false,
        "geo-update-interval": 24,
        "geodata-mode": false,
        "geox-url": {
            "geoip": "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip-lite.dat",
            "geosite": "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat",
            "mmdb": "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
            "asn": "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/GeoLite2-ASN.mmdb"
        }
    })
}

/// `template.ts` 的 `defaultProfileConfig`。
pub fn default_profile_config() -> Value {
    json!({ "items": [] })
}

/// `template.ts` 的 `defaultOverrideConfig`。
pub fn default_override_config() -> Value {
    json!({ "items": [] })
}

/// `template.ts` 的 `defaultProfile`。
#[allow(dead_code)] // getProfileStr 已在 files.rs 内联一份默认字符串
pub fn default_profile() -> Value {
    json!({
        "proxies": [],
        "proxy-groups": [],
        "rules": []
    })
}

/// 当前运行平台（darwin/win32/linux），与 node `process.platform` 一致。
pub fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        "linux"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_match_app_config_constants() {
        assert_eq!(MIHOMO_MIXED_PORT, 7890);
        assert_eq!(MIHOMO_SOCKS_PORT, 7891);
        assert_eq!(MIHOMO_HTTP_PORT, 7892);
        assert_eq!(MIHOMO_REDIR_PORT, 0);
        assert_eq!(MIHOMO_TPROXY_PORT, 0);
    }

    #[test]
    fn tun_device_is_platform_specific() {
        assert_eq!(default_mihomo_tun_device("darwin"), "utun1500");
        assert_eq!(default_mihomo_tun_device("win32"), "Mihomo");
        assert_eq!(default_mihomo_tun_device("linux"), "Mihomo");
    }

    #[test]
    fn controled_config_has_expected_ports() {
        let c = default_controled_mihomo_config("darwin");
        assert_eq!(c["mixed-port"], 7890);
        assert_eq!(c["port"], 7892);
        assert_eq!(c["mode"], "rule");
        assert_eq!(c["tun"]["device"], "utun1500");
        assert_eq!(c["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(c["sniffer"]["enable"], true);
    }

    #[test]
    fn bootstrap_dns_uses_plain_udp() {
        // 引导 DNS 走 DoT（853 端口）时，端口被封就会全部域名解析失败、所有节点超时
        let dns = dns_config();
        let list = dns["default-nameserver"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(list.len() >= 2, "至少两个备选");
        for v in list {
            let s = v.as_str().unwrap_or_default();
            assert!(!s.contains("://"), "引导 DNS 不能带协议：{s}");
        }
    }
}

//! SSRF 防护：私网 / 环回 / 保留 IP 与 localhost 判定，语义对照
//! `src/main/resolve/plugin/net-guard.ts`。
//!
//! TS 的 `createGuardedLookup` 是一个 Node 特定 lookup 回调（注入 `dns.lookup`），
//! 在 reqwest 里无法等价注入同名的 DNS 回调；这里保留纯判定函数（字面量的可控部分），
//! 并额外提供 `guarded_addresses`（先解析、全部公网才放行）给加固客户端在直连模式复用，
//! 语义与 guarded lookup 的“全地址公网才放行”一致。

fn is_private_ipv4(ip: &str) -> bool {
    let parts: Vec<Option<i64>> = ip
        .split('.')
        .map(|s| s.parse::<i64>().ok().filter(|n| *n >= 0 && *n <= 255))
        .collect();
    if parts.len() != 4 || parts.iter().any(|p| p.is_none()) {
        return true;
    }
    let p: Vec<i64> = parts.iter().map(|p| p.unwrap()).collect();
    let (a, b) = (p[0], p[1]);
    if a == 0
        || a == 10
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0)
        || (a == 192 && b == 0 && p[2] == 2)
        || (a == 192 && b == 168)
        || (a == 100 && (64..=127).contains(&b))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && p[2] == 100)
        || (a == 203 && b == 0 && p[2] == 113)
        || a >= 224
    {
        return true;
    }
    false
}

/// 展开 IPv6 为 8 个 16-bit hextet；无法解析返回 None（对照 TS 的 `expandIpv6`）。
fn expand_ipv6(input: &str) -> Option<[u16; 8]> {
    let mut ip = input.to_ascii_lowercase();
    if let Some(pct) = ip.find('%') {
        ip.truncate(pct);
    }

    let halves: Vec<&str> = ip.split("::").collect();
    if halves.len() > 2 {
        return None;
    }

    let parse_groups = |s: &str| -> Option<Vec<u16>> {
        if s.is_empty() {
            return Some(Vec::new());
        }
        let groups: Vec<&str> = s.split(':').collect();
        let mut out = Vec::new();
        for (i, g) in groups.iter().enumerate() {
            if g.contains('.') {
                // 内嵌 IPv4 点分，只允许出现在最后一组
                if i != groups.len() - 1 {
                    return None;
                }
                let o: Vec<Option<i64>> = g
                    .split('.')
                    .map(|n| n.parse::<i64>().ok().filter(|v| *v >= 0 && *v <= 255))
                    .collect();
                if o.len() != 4 || o.iter().any(|v| v.is_none()) {
                    return None;
                }
                let o: Vec<i64> = o.iter().map(|v| v.unwrap()).collect();
                out.push((((o[0] << 8) | o[1]) & 0xffff) as u16);
                out.push((((o[2] << 8) | o[3]) & 0xffff) as u16);
            } else {
                if g.is_empty() || g.len() > 4 || !g.chars().all(|c| c.is_ascii_hexdigit()) {
                    return None;
                }
                out.push(u16::from_str_radix(g, 16).ok()?);
            }
        }
        Some(out)
    };

    let head = parse_groups(halves[0])?;
    let groups = if halves.len() == 2 {
        let tail = parse_groups(halves[1])?;
        let missing = 8usize.checked_sub(head.len() + tail.len())?;
        if missing < 1 {
            return None;
        }
        let mut g = Vec::with_capacity(8);
        g.extend_from_slice(&head);
        g.extend(std::iter::repeat_n(0, missing));
        g.extend_from_slice(&tail);
        g
    } else {
        head
    };
    if groups.len() != 8 {
        return None;
    }
    let mut out = [0u16; 8];
    out.copy_from_slice(&groups);
    Some(out)
}

fn is_private_ipv6(ip: &str) -> bool {
    let Some(h) = expand_ipv6(ip) else {
        return true; // fail closed
    };
    if h.iter().all(|x| *x == 0) {
        return true; // ::
    }
    if h[..7].iter().all(|x| *x == 0) && h[7] == 1 {
        return true; // ::1
    }
    if h[0] & 0xffc0 == 0xfe80 {
        return true; // fe80::/10
    }
    if h[0] & 0xfe00 == 0xfc00 {
        return true; // fc00::/7
    }
    if h[0] == 0x0100 && h[1] == 0 && h[2] == 0 && h[3] == 0 {
        return true; // 100::/64
    }
    if h[0] == 0x2001 && h[1] == 0x0db8 {
        return true; // 2001:db8::/32
    }
    if h[0] == 0x2002 {
        return true; // 6to4
    }
    if h[0] & 0xff00 == 0xff00 {
        return true; // ff00::/8
    }
    // IPv4-mapped ::ffff:a.b.c.d
    if h[0] == 0 && h[1] == 0 && h[2] == 0 && h[3] == 0 && h[4] == 0 && h[5] == 0xffff {
        let v4 = format!(
            "{}.{}.{}.{}",
            (h[6] >> 8) & 0xff,
            h[6] & 0xff,
            (h[7] >> 8) & 0xff,
            h[7] & 0xff
        );
        return is_private_ipv4(&v4);
    }
    false
}

/// `isPrivateIp`：合法 IPv4/IPv6 判定；不合法输入一律视为不安全（true）。
pub fn is_private_ip(ip: &str) -> bool {
    if is_ipv4_literal(ip) {
        is_private_ipv4(ip)
    } else if is_ipv6_literal(ip) {
        is_private_ipv6(ip)
    } else {
        true
    }
}

fn is_ipv4_literal(ip: &str) -> bool {
    let parts: Vec<&str> = ip.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn is_ipv6_literal(ip: &str) -> bool {
    ip.contains(':')
}

/// `isForbiddenHost`：私网/环回/保留 IP literal，或 localhost/*.localhost/尾点变体。
pub fn is_forbidden_host(host: &str) -> bool {
    let mut h = host.trim().to_ascii_lowercase();
    if h.starts_with('[') && h.ends_with(']') {
        h = h[1..h.len() - 1].to_string();
    }
    if h.ends_with('.') {
        h.pop();
    }
    if h.is_empty() {
        return true;
    }
    if h == "localhost" || h.ends_with(".localhost") {
        return true;
    }
    if (is_ipv4_literal(&h) || is_ipv6_literal(&h)) && is_private_ip(&h) {
        return true;
    }
    false
}

/// 校验一组解析出的地址：全部公网才放行，否则返回被拒地址（对照 guarded lookup）。
pub fn guarded_addresses(addrs: &[(String, u16)]) -> Result<(), String> {
    if addrs.is_empty() {
        return Err("No addresses resolved".to_string());
    }
    for (addr, _family) in addrs {
        if is_private_ip(addr) {
            return Err(format!("Refusing to connect to non-public address: {addr}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbids_localhost_variants() {
        for h in [
            "localhost",
            "LocalHost",
            "localhost.",
            "foo.localhost",
            "foo.localhost.",
        ] {
            assert!(is_forbidden_host(h), "{h}");
        }
    }

    #[test]
    fn forbids_private_literals() {
        for h in ["127.0.0.1", "10.0.0.5", "[::1]", "", "0.0.0.0"] {
            assert!(is_forbidden_host(h), "{h:?}");
        }
    }

    #[test]
    fn allows_public_hostnames() {
        for h in [
            "panel.xx.com",
            "gw.front.com",
            "localhost.com",
            "mylocalhost",
        ] {
            assert!(!is_forbidden_host(h), "{h}");
        }
    }

    #[test]
    fn flags_private_ips() {
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "::1",
            "::",
            "100::1",
            "2001:db8::1",
            "2002:c0a8:0101::1",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:7f00:1",
            "::ffff:0a00:1",
            "::ffff:c0a8:101",
            "::ffff:a9fe:a9fe",
            "febf::1",
            "0:0:0:0:0:0:0:1",
        ] {
            assert!(is_private_ip(ip), "{ip}");
        }
    }

    #[test]
    fn allows_public_ips() {
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700:4700::1111",
        ] {
            assert!(!is_private_ip(ip), "{ip}");
        }
    }

    #[test]
    fn treats_invalid_as_unsafe() {
        assert!(is_private_ip("not-an-ip"));
        assert!(is_private_ip(":::1"));
        assert!(is_private_ip("gg::1"));
    }

    #[test]
    fn guarded_addresses_accepts_public_and_rejects_private() {
        assert!(guarded_addresses(&[("1.1.1.1".to_string(), 4)]).is_ok());
        assert!(
            guarded_addresses(&[("1.1.1.1".to_string(), 4), ("127.0.0.1".to_string(), 4)]).is_err()
        );
        assert!(guarded_addresses(&[]).is_err());
    }
}

//! 网关 origin / 端点 path 的字面校验，语义对照 `src/main/resolve/plugin/gateway-url.ts`。

use super::net_guard::is_forbidden_host;

/// `parseGatewayOrigin`：https、无 userinfo、无 path/query/fragment、host 非私网/环回/localhost。
/// 合法返回归一化 origin（scheme + host[+port]），非法返回 None。
pub fn parse_gateway_origin(v: &str) -> Option<String> {
    let u = url::Url::parse(v).ok()?;
    if u.scheme() != "https" {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    if u.query().is_some() || u.fragment().is_some() {
        return None;
    }
    if u.path() != "/" {
        return None;
    }
    let host = u.host_str()?;
    if is_forbidden_host(host) {
        return None;
    }
    Some(u.origin().ascii_serialization())
}

/// `isValidEndpointPath`：以 `/` 开头的相对 path，不含 scheme/host/query/fragment/反斜杠。
pub fn is_valid_endpoint_path(v: &str) -> bool {
    if !v.starts_with('/') {
        return false;
    }
    if v.starts_with("//") || v.contains('\\') || v.contains('?') || v.contains('#') {
        return false;
    }
    // 拒绝 `scheme:` 形态（WHATWG URL 在 http(s) 下把 `\` 当 `/`，这里提前拦截逃逸）
    if v.len() >= 2 && v[1..].contains(':') {
        let bytes = v.as_bytes();
        if bytes[0].is_ascii_alphabetic() {
            return false;
        }
        // 精确复刻 `^[a-z][a-z0-9+.-]*:/i`：首字符字母，接下来是 scheme 字符直到 `:`
        let mut i = 1;
        while i < bytes.len() && bytes[i] != b':' {
            let c = bytes[i] as char;
            if !(c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-') {
                break;
            }
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b':' {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_https_origin() {
        assert_eq!(
            parse_gateway_origin("https://gw.front.com").as_deref(),
            Some("https://gw.front.com")
        );
        assert_eq!(
            parse_gateway_origin("https://gw.front.com:8443").as_deref(),
            Some("https://gw.front.com:8443")
        );
        assert_eq!(
            parse_gateway_origin("https://gw.front.com/").as_deref(),
            Some("https://gw.front.com")
        );
    }

    #[test]
    fn rejects_bad_origins() {
        for v in [
            "http://gw.front.com",
            "https://gw.front.com/base",
            "https://gw.front.com/?x=1",
            "https://gw.front.com/#f",
            "https://u:p@gw.front.com",
            "https://127.0.0.1",
            "https://10.0.0.5",
            "https://[::1]",
            "https://localhost",
            "https://foo.localhost",
            "https://localhost.",
        ] {
            assert_eq!(parse_gateway_origin(v), None, "{v}");
        }
    }

    #[test]
    fn rejects_non_string_origin_shape() {
        assert_eq!(parse_gateway_origin("123"), None);
        assert_eq!(parse_gateway_origin(""), None);
    }

    #[test]
    fn accepts_valid_endpoint_paths() {
        assert!(is_valid_endpoint_path("/config"));
        assert!(is_valid_endpoint_path("/v2/config"));
    }

    #[test]
    fn rejects_invalid_endpoint_paths() {
        for v in [
            "//evil.example/config",
            "https://evil.example/config",
            "/config?x=1",
            "/config#f",
            "config",
            "/\\evil.example/config",
            "/\\localhost/config",
            "/foo\\bar",
        ] {
            assert!(!is_valid_endpoint_path(v), "{v}");
        }
    }
}

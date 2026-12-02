//! 插件加固 HTTP 客户端，语义对照 `src/main/resolve/plugin/http-client.ts`。
//!
//! TS 用 Node 的 `http/https` + `HttpProxyAgent` + guarded lookup；这里用 reqwest 复刻：
//! 直连 `no_proxy`（不经过我们自己的系统代理），代理模式走 `http://host:port`，
//! 拒绝跟随重定向、限制响应大小、校验请求头。

use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct PluginRequestOptions {
    pub method: Method,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub timeout_ms: u64,
    pub max_bytes: usize,
    pub proxy: Option<(String, u16)>,
    /// 直连（无代理）且为 true 时，连接前先解析 host 并校验全部公网（对齐 TS 的 guarded lookup）。
    pub guard_dns: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Method {
    #[default]
    Get,
    Post,
}

impl Method {
    fn as_reqwest(&self) -> reqwest::Method {
        match self {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PluginResponse {
    pub status: u16,
    #[allow(dead_code)] // 与 TS `headers` 对齐（响应头）
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

const FORBIDDEN_HEADERS: [&str; 4] = ["host", "content-length", "connection", "transfer-encoding"];
const MAX_HEADERS: usize = 32;
const MAX_HEADER_NAME_LEN: usize = 128;
const MAX_HEADER_VALUE_LEN: usize = 4096;
const MAX_HEADER_BYTES: usize = 16 * 1024;

/// `validateHeaders` 的纯逻辑（返回去重后的合法头；错误文案与 TS 一致）。
pub fn validate_headers(
    input: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    if input.len() > MAX_HEADERS {
        return Err("Request headers too large".to_string());
    }
    let mut headers = BTreeMap::new();
    let mut total = 0usize;
    for (k, v) in input {
        if FORBIDDEN_HEADERS.contains(&k.to_ascii_lowercase().as_str()) {
            return Err(format!("Forbidden header: {k}"));
        }
        let name_bytes = k.len();
        let value_bytes = v.len();
        if name_bytes > MAX_HEADER_NAME_LEN || value_bytes > MAX_HEADER_VALUE_LEN {
            return Err("Request headers too large".to_string());
        }
        total += name_bytes + value_bytes;
        headers.insert(k.clone(), v.clone());
    }
    if total > MAX_HEADER_BYTES {
        return Err("Request headers too large".to_string());
    }
    Ok(headers)
}

/// `requestOnce`：单次请求，拒绝重定向，限制响应大小。
pub async fn request_once(
    url_str: &str,
    opts: &PluginRequestOptions,
) -> Result<PluginResponse, String> {
    let url = url::Url::parse(url_str).map_err(|_| "Invalid URL".to_string())?;
    let scheme = url.scheme();
    if scheme != "https" && scheme != "http" {
        return Err(format!("Unsupported protocol: {scheme}"));
    }

    let headers = validate_headers(&opts.headers)?;

    // SSRF 防护（直连模式）：先解析全部地址，全部公网才放行（对齐 createGuardedLookup）。
    if opts.guard_dns && opts.proxy.is_none() {
        let host = url.host_str().map(|s| s.to_string()).unwrap_or_default();
        // 字面 private/localhost 已在 url 校验层拦截，这里只对“域名解析到私网”做二次防线；
        // 字面 IP 直接走 is_private_ip 判定。
        if !host.is_empty() {
            let mut addrs = Vec::new();
            if let Ok(parsed) = host.parse::<std::net::IpAddr>() {
                addrs.push(parsed.to_string());
            } else {
                match tokio::net::lookup_host((
                    host.as_str(),
                    url.port_or_known_default().unwrap_or(0),
                ))
                .await
                {
                    Ok(iter) => {
                        for a in iter {
                            addrs.push(a.ip().to_string());
                        }
                    }
                    Err(_) => return Err("No addresses resolved".to_string()),
                }
            }
            let guarded: Vec<(String, u16)> = addrs.into_iter().map(|a| (a, 0u16)).collect();
            super::net_guard::guarded_addresses(&guarded)?;
        }
    }

    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(opts.timeout_ms.max(1)))
        .redirect(reqwest::redirect::Policy::none());
    if let Some((host, port)) = &opts.proxy {
        let proxy = reqwest::Proxy::all(format!("http://{host}:{port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }

    let client = builder
        .build()
        .map_err(|e| format!("build http client: {e}"))?;
    let method = opts.method.as_reqwest();
    let mut req = client.request(method, url.clone());
    for (k, v) in &headers {
        req = req.header(k, v);
    }
    // Content-Length 由 reqwest 自动设置；显式 body 时只设 body。
    let body = opts.body.clone();
    let response = if let Some(body) = body {
        req.body(body).send().await
    } else {
        req.send().await
    };

    let response = response.map_err(|e| {
        if e.is_timeout() {
            "Request timed out".to_string()
        } else {
            e.to_string()
        }
    })?;

    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(format!("Refusing to follow redirect (status {status})"));
    }

    let resp_headers: BTreeMap<String, String> = response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_ascii_lowercase(),
                v.to_str().unwrap_or("").to_string(),
            )
        })
        .collect();

    // 限制响应大小：读满 max_bytes+1，超过则拒绝。
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > opts.max_bytes {
        return Err("Response too large".to_string());
    }

    Ok(PluginResponse {
        status,
        headers: resp_headers,
        body: String::from_utf8_lossy(&bytes).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_forbidden_headers() {
        let mut h = BTreeMap::new();
        h.insert("Host".to_string(), "evil".to_string());
        assert!(validate_headers(&h).unwrap_err().contains("Forbidden"));
    }

    #[test]
    fn rejects_too_many_headers() {
        let mut h = BTreeMap::new();
        for i in 0..33 {
            h.insert(format!("X-Test-{i}"), "v".to_string());
        }
        assert!(validate_headers(&h).unwrap_err().contains("too large"));
    }

    #[test]
    fn rejects_oversized_header_value() {
        let mut h = BTreeMap::new();
        h.insert("X-Large".to_string(), "x".repeat(16 * 1024 + 1));
        assert!(validate_headers(&h).unwrap_err().contains("too large"));
    }

    #[test]
    fn accepts_normal_headers() {
        let mut h = BTreeMap::new();
        h.insert("Content-Type".to_string(), "application/json".to_string());
        let out = validate_headers(&h).unwrap();
        assert_eq!(
            out.get("Content-Type").map(|s| s.as_str()),
            Some("application/json")
        );
    }
}

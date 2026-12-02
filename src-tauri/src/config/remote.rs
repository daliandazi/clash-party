//! 订阅远程下载（L1 part D），语义对照 `src/main/config/profile.ts` 的
//! `fetchAndValidateSubscription` / `createProfile` 里的下载与头解析逻辑。
//!
//! HTTP 用 reqwest：直连时 `no_proxy`（不能走系统代理，代理就是我们自己），`useProxy`
//! 时用 `http://127.0.0.1:{mixed-port}` 代理。

use std::time::Duration;

use serde_json::{Map, Value};

/// 与 TS 一致：定时器上限换算成分钟。
const MAX_TIMER_DELAY_MS: u64 = 2_147_483_647;
pub(crate) const MAX_PROFILE_INTERVAL_MINUTES: u64 = MAX_TIMER_DELAY_MS / (60 * 1000);

/// 下载参数。
pub(crate) struct FetchOptions {
    pub url: String,
    pub use_proxy: bool,
    pub mixed_port: u16,
    pub user_agent: String,
    pub age_secret_key: String,
    pub auth_token: String,
    pub timeout: Duration,
}

/// 下载结果：原始文本 + 归一化的小写响应头。
pub(crate) struct FetchResult {
    pub data: String,
    pub headers: Map<String, Value>,
}

/// `redactSubscriptionUrl`：URL 里的用户名/密码与 query 打码（用于日志）。
pub(crate) fn redact_subscription_url(url: &str) -> String {
    // 若解析失败（无 `://` 结构），退回到 TS 的 catch：query 打码后返回。
    let Some(scheme_idx) = url.find("://") else {
        return redact_query(url.to_string());
    };
    let scheme_end = scheme_idx + 3;
    let after_scheme = &url[scheme_end..];

    // 找到 userinfo 结束的 `@`（必须出现在 path 第一个 `/` 之前）
    let first_slash = after_scheme.find('/');
    let userinfo_end = match after_scheme.find('@') {
        Some(at) if first_slash.map(|s| at < s).unwrap_or(true) => Some(at),
        _ => None,
    };

    let mut redacted = match userinfo_end {
        Some(at) => {
            let mut s = String::with_capacity(url.len() + 3);
            s.push_str(&url[..scheme_end]);
            s.push_str("***@");
            s.push_str(&after_scheme[at + 1..]);
            s
        }
        None => url.to_string(),
    };
    // query 打码
    redacted = redact_query(redacted);
    redacted
}

fn redact_query(s: String) -> String {
    match s.find('?') {
        Some(idx) => format!("{}?***", &s[..idx]),
        None => s,
    }
}

/// 归一化响应头为小写键（多值用 `, ` 连接），对照 `normalizeAxiosHeaders`。
pub(crate) fn lowercase_join_headers(headers: &reqwest::header::HeaderMap) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in headers {
        let k = key.as_str().to_ascii_lowercase();
        let v = value
            .to_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|_| String::new());
        out.insert(k, Value::String(v));
    }
    out
}

/// `parseFilename`：content-disposition 解析文件名。
/// 形如 `attachment;filename=xxx.yaml` 或 `...; filename*=UTF-8''%xx%xx%xx`。
pub(crate) fn parse_filename(str: &str) -> String {
    // `filename*=...''%xx` 优先（TS 的 /filename\*=.*''/ 分支）
    if let Some(start) = str.find("filename*=") {
        let after = &str[start + "filename*=".len()..];
        if let Some(qq) = after.find("''") {
            let encoded = after[qq + 2..].split(';').next().unwrap_or("").trim();
            if !encoded.is_empty()
                && let Ok(decoded) = percent_decode(encoded)
            {
                return decoded;
            }
        }
    }
    // `filename=` 分支
    if let Some(pos) = str.find("filename=") {
        let after = &str[pos + "filename=".len()..];
        let value = after.split(';').next().unwrap_or("").trim();
        let value = value.trim_matches(|c| c == '"' || c == '\'');
        if !value.is_empty() {
            return value.to_string();
        }
    }
    "Remote File".to_string()
}

/// 最小 percent 解码（`%xx` 与 `+`），用于 content-disposition 的 filename*。
pub(crate) fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push(((h << 4) | l) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|e| e.to_string())
}

/// `parseSubinfo`：`upload=1; download=2; ...` → `{upload, download, total, expire}`。
pub(crate) fn parse_subinfo(str: &str) -> Value {
    let mut obj = Map::new();
    for part in str.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            let val = v.trim().parse::<f64>().unwrap_or(0.0);
            obj.insert(key.to_string(), Value::from(val));
        }
    }
    Value::Object(obj)
}

/// `profile-update-interval`（小时）→ 分钟，向上取整，上限 `MAX_PROFILE_INTERVAL_MINUTES`。
pub(crate) fn profile_update_interval_minutes(hours: f64) -> Option<u64> {
    if !hours.is_finite() || hours <= 0.0 {
        return None;
    }
    Some(((hours * 60.0).ceil() as u64).min(MAX_PROFILE_INTERVAL_MINUTES))
}

/// `parsedProfileSummary`（仅用于日志，尽量贴近 TS 的输出形状）。
pub(crate) fn parsed_profile_summary(parsed: &Value) -> Value {
    let obj = parsed.as_object();
    let top_keys = obj.map(|o| o.keys().take(20).cloned().collect::<Vec<_>>());
    let proxies = parsed.get("proxies");
    let proxy_providers = parsed.get("proxy-providers");
    let proxy_count = proxies.and_then(|p| p.as_array()).map(|a| a.len());
    let provider_count = proxy_providers.and_then(|p| p.as_object()).map(|o| o.len());

    serde_json::json!({
        "topKeys": top_keys,
        "hasProxies": proxies.is_some(),
        "hasProxyProviders": proxy_providers.is_some(),
        "proxyCount": proxy_count,
        "providerCount": provider_count,
    })
}

/// 校验已解密内容是否为合法订阅 YAML，返回错误消息（与 TS 的 throw 文案一致）。
/// 返回 `Result<Value, String>`：成功返回解析后的对象。
pub(crate) fn validate_fetched_yaml(decrypted: &str) -> Result<Value, String> {
    let parsed = crate::yaml::parse_raw(decrypted);
    // TS 的 `parse` 对 falsy（null/空文档）回退为 `{}`，其余非 object 保留原样。
    if parsed.is_null() {
        return Err("Subscription failed: Profile missing proxies or providers".to_string());
    }
    if !parsed.is_object() {
        return Err("Subscription failed: Profile is not a valid YAML".to_string());
    }
    if parsed.get("proxies").is_none() && parsed.get("proxy-providers").is_none() {
        return Err("Subscription failed: Profile missing proxies or providers".to_string());
    }
    Ok(parsed)
}

/// `fetchAndValidateSubscription`：下载、校验状态码、age 解密、YAML 校验。
pub(crate) async fn fetch_subscription(options: &FetchOptions) -> Result<FetchResult, String> {
    let FetchOptions {
        url,
        use_proxy,
        mixed_port,
        user_agent,
        age_secret_key,
        auth_token,
        timeout,
    } = options;
    let redacted_url = redact_subscription_url(url);
    let fetch_mode = if *use_proxy { "proxy" } else { "direct" };

    // 每次下载单独建 client：直连 no_proxy，代理走 http://127.0.0.1:mixed-port。
    let builder = reqwest::Client::builder();
    let builder = if *use_proxy && *mixed_port != 0 {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder.proxy(proxy)
    } else {
        builder.no_proxy()
    };
    let client = builder
        .timeout(*timeout)
        .build()
        .map_err(|e| format!("build http client: {e}"))?;

    log::info!(
        "Fetching remote profile url={redacted_url} mode={fetch_mode} timeout={}ms auth={}",
        timeout.as_millis(),
        if auth_token.is_empty() { "no" } else { "yes" }
    );

    let mut req = client
        .get(url)
        .header("User-Agent", user_agent)
        .header("Accept-Encoding", "identity");
    if !auth_token.is_empty() {
        req = req.header("Authorization", auth_token);
    }

    let resp = req.send().await.map_err(|e| {
        log::warn!("Remote profile request failed url={redacted_url} mode={fetch_mode}: {e}");
        format!("Remote profile request failed: {e}")
    })?;

    let status = resp.status();
    let headers = lowercase_join_headers(resp.headers());
    let data = resp
        .text()
        .await
        .map_err(|e| format!("Remote profile body read failed: {e}"))?;

    log::info!(
        "Remote profile response url={redacted_url} mode={fetch_mode} status={} contentType={} bytes={}",
        status.as_u16(),
        headers
            .get("content-type")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        data.len()
    );

    if !status.is_success() {
        log::warn!(
            "Remote profile request rejected url={redacted_url} mode={fetch_mode} status={}",
            status.as_u16()
        );
        return Err(format!(
            "Subscription failed: Request status code {}",
            status.as_u16()
        ));
    }

    let decrypted = crate::age::decrypt_age_content(&data, age_secret_key, "subscription")?;
    let parsed = validate_fetched_yaml(&decrypted)?;
    let _ = parsed;
    log::info!(
        "Remote profile parsed url={redacted_url} mode={fetch_mode} summary={}",
        parsed_profile_summary(&crate::yaml::parse(&decrypted))
    );

    Ok(FetchResult { data, headers })
}

/// `createOverride` 的远程下载：GET + http 代理（mixed-port），状态码非 2xx 报错。
pub(crate) async fn fetch_override(url: &str, mixed_port: u16) -> Result<String, String> {
    let builder = reqwest::Client::builder();
    // 混合端口为 0 表示代理关闭，此时必须直连（对照 `createOverride` 的 proxy=false 判断）
    let builder = if mixed_port == 0 {
        builder.no_proxy()
    } else {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder.proxy(proxy)
    };
    let client = builder
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("build http client: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Override download failed: {e}"))?;
    let status = resp.status();
    let data = resp
        .text()
        .await
        .map_err(|e| format!("Override download body read failed: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "Override download failed: status {}",
            status.as_u16()
        ));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_credentials_and_query() {
        assert_eq!(
            redact_subscription_url("https://user:pass@example.com/sub?token=abc"),
            "https://***@example.com/sub?***"
        );
        // 无 credentials，仅 query
        assert_eq!(
            redact_subscription_url("https://example.com/sub?token=abc"),
            "https://example.com/sub?***"
        );
        // 无 query，含 credentials
        assert_eq!(
            redact_subscription_url("https://user:pass@example.com/sub"),
            "https://***@example.com/sub"
        );
        // 无 scheme
        assert_eq!(redact_subscription_url("plain-text"), "plain-text");
    }

    #[test]
    fn parses_disposition_filenames() {
        assert_eq!(parse_filename("attachment;filename=xxx.yaml"), "xxx.yaml");
        assert_eq!(parse_filename("inline; filename=\"a b.yaml\""), "a b.yaml");
        assert_eq!(parse_filename("no filename here"), "Remote File");
    }

    #[test]
    fn parses_subinfo() {
        assert_eq!(
            parse_subinfo("upload=1234; download=2234; total=1024000; expire=2218532293"),
            json!({"upload": 1234.0, "download": 2234.0, "total": 1024000.0, "expire": 2218532293.0})
        );
        assert_eq!(parse_subinfo(""), json!({}));
    }

    #[test]
    fn computes_profile_update_interval() {
        assert_eq!(profile_update_interval_minutes(1.0), Some(60));
        assert_eq!(profile_update_interval_minutes(0.5), Some(30));
        assert_eq!(profile_update_interval_minutes(0.0), None);
        assert_eq!(profile_update_interval_minutes(-1.0), None);
        assert_eq!(profile_update_interval_minutes(f64::NAN), None);
    }

    #[test]
    fn validates_fetched_yaml() {
        let err = validate_fetched_yaml("just a string").unwrap_err();
        assert!(err.contains("not a valid YAML"), "{err}");
        let err2 = validate_fetched_yaml("mode: rule\n").unwrap_err();
        assert!(err2.contains("missing proxies"), "{err2}");
        assert!(validate_fetched_yaml("proxies:\n  - a\n").is_ok());
        assert!(validate_fetched_yaml("proxy-providers:\n  p: {}\n").is_ok());
    }

    #[test]
    fn percent_decodes() {
        assert_eq!(percent_decode("%E4%B8%AD%20%E6%96%87").unwrap(), "中 文");
        assert_eq!(percent_decode("a+b").unwrap(), "a b");
    }
}

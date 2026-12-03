//! 网关协议（enroll / challenge / fetchConfig / revoke），语义对照
//! `src/main/resolve/plugin/gateway.ts`。签名与设备密钥见 `device`，网络走 `http_client`。

use serde_json::Value;

use super::device::{OP_CONFIG, OP_REVOKE, build_sign_input, sign_request};
use super::http_client::{Method, PluginRequestOptions, request_once};

const MAX_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayTarget {
    pub gateway: String,
    pub endpoints: GatewayEndpoints,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayEndpoints {
    pub enroll: String,
    pub challenge: String,
    pub config: String,
    pub revoke: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayErrorKind {
    Revoked,
    Retired,
    Unreachable,
    Transient,
}

impl GatewayErrorKind {
    fn as_str(self) -> &'static str {
        match self {
            GatewayErrorKind::Revoked => "revoked",
            GatewayErrorKind::Retired => "retired",
            GatewayErrorKind::Unreachable => "unreachable",
            GatewayErrorKind::Transient => "transient",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GatewayError {
    pub kind: GatewayErrorKind,
    pub message: String,
    #[allow(dead_code)] // 与 TS `status?` 对齐
    pub status: Option<u16>,
}

impl GatewayError {
    fn new(kind: GatewayErrorKind, message: String, status: Option<u16>) -> Self {
        GatewayError {
            kind,
            message,
            status,
        }
    }
}

impl std::fmt::Display for GatewayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for GatewayError {}

/// 网络选项：与 TS `GatewayNet` 对齐（lookup 由 http_client 的 guard_dns 承担）。
#[derive(Debug, Clone, Default)]
pub struct GatewayNet {
    pub timeout: u64,
    pub proxy: Option<(String, u16)>,
}

/// 单次请求的原始结果（对照 TS `RawResult`）。
struct RawResult {
    status: u16,
    json: Option<Value>,
    text: String,
}

/// `urlOf`：端点拼到网关 origin 上，并做“第二道防线”校验（防端点逃逸到其它 host）。
fn url_of(t: &GatewayTarget, ep: &str) -> Result<String, GatewayError> {
    let base = url::Url::parse(&t.gateway)
        .map_err(|_| GatewayError::new(GatewayErrorKind::Transient, "bad gateway".into(), None))?;
    let joined = base
        .join(ep)
        .map_err(|_| GatewayError::new(GatewayErrorKind::Transient, "bad endpoint".into(), None))?;
    if joined.origin() != base.origin() {
        return Err(GatewayError::new(
            GatewayErrorKind::Transient,
            "endpoint escaped gateway origin".into(),
            None,
        ));
    }
    Ok(joined.to_string())
}

/// `classify`：把 HTTP 结果分类为 GatewayError（或 None）。
fn classify(r: &RawResult) -> Option<GatewayError> {
    let json_error = r
        .json
        .as_ref()
        .and_then(|j| j.get("error"))
        .and_then(|v| v.as_str());
    if r.status == 410 || json_error == Some("gateway_retired") {
        return Some(GatewayError::new(
            GatewayErrorKind::Retired,
            "gateway retired".into(),
            Some(r.status),
        ));
    }
    if json_error == Some("revoked") || json_error == Some("device_revoked") {
        return Some(GatewayError::new(
            GatewayErrorKind::Revoked,
            "device revoked".into(),
            Some(r.status),
        ));
    }
    if r.status < 200 || r.status >= 300 {
        return Some(GatewayError::new(
            GatewayErrorKind::Transient,
            format!("gateway status {}", r.status),
            Some(r.status),
        ));
    }
    None
}

/// `isUnreachable`：把 Node 错误码映射为“不可达/已退役”信号（spec §5）。
fn is_unreachable(err: &str) -> bool {
    const CODES: [&str; 10] = [
        "ENOTFOUND",
        "EAI_AGAIN",
        "ECONNREFUSED",
        "ECONNRESET",
        "EHOSTUNREACH",
        "ENETUNREACH",
        "EHOSTDOWN",
        "ENETDOWN",
        "EPIPE",
        "EPROTO",
    ];
    if CODES.iter().any(|c| err.contains(c)) {
        return true;
    }
    // TLS/证书类错误（ERR_TLS_* / ERR_SSL_* / CERT_* / SELF_SIGNED_* / UNABLE_TO_* / DEPTH_ZERO_*）
    [
        "ERR_TLS",
        "ERR_SSL",
        "CERT_",
        "SELF_SIGNED_",
        "UNABLE_TO_",
        "DEPTH_ZERO_",
    ]
    .iter()
    .any(|p| err.contains(p))
}

/// `postJson`：POST JSON，把网络错误映射为 GatewayError（unreachable 或 transient）。
async fn post_json(url: &str, body: Value, net: &GatewayNet) -> Result<RawResult, GatewayError> {
    let opts = PluginRequestOptions {
        method: Method::Post,
        headers: [("Content-Type".to_string(), "application/json".to_string())]
            .into_iter()
            .collect(),
        body: Some(serde_json::to_string(&body).unwrap_or_default()),
        timeout_ms: net.timeout,
        max_bytes: MAX_BYTES,
        proxy: net.proxy.clone(),
        guard_dns: net.proxy.is_none(),
    };
    let res = request_once(url, &opts).await.map_err(|e| {
        GatewayError::new(
            if is_unreachable(&e) {
                GatewayErrorKind::Unreachable
            } else {
                GatewayErrorKind::Transient
            },
            e,
            None,
        )
    })?;

    let json: Option<Value> = match serde_json::from_str::<Value>(&res.body) {
        Ok(v) if v.is_object() => Some(v),
        _ => None,
    };
    Ok(RawResult {
        status: res.status,
        json,
        text: res.body,
    })
}

/// `isAsciiToken`：可见 ASCII、无空白/控制字符，长度 1..max。
fn is_ascii_token(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.chars()
            .all(|c| c.is_ascii() && (0x21..=0x7e).contains(&(c as u8)))
}

/// `isB64Bytes`：标准 base64（带 padding），解码恰为 n 字节、再编码可还原。
fn is_b64_bytes(s: &str, n: usize) -> bool {
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=')
    {
        return false;
    }
    let Ok(buf) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s) else {
        return false;
    };
    buf.len() == n && base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &buf) == s
}

/// `isClashConfig`：解析 YAML 后含 `proxies` 或 `proxy-providers`。
/// 对照 TS `Boolean(obj['proxies'] || obj['proxy-providers'])`：字段需为“真值”，
/// 即 `null`/空数组/空对象/空字符串/`false`/`0` 都不算。
pub fn is_clash_config(yaml_text: &str) -> bool {
    let obj = crate::yaml::parse(yaml_text);
    is_truthy(obj.get("proxies")) || is_truthy(obj.get("proxy-providers"))
}

/// JS truthiness 的近似：与 `Boolean(x)` 一致的 falsy 值返回 false。
fn is_truthy(v: Option<&Value>) -> bool {
    match v {
        None => false,
        Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|i| i != 0).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

#[derive(Debug, Clone)]
pub struct EnrollBody {
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub device_pub_key: String,
    pub device_id: String,
}

/// `enroll`。
pub async fn enroll(
    t: &GatewayTarget,
    body: &EnrollBody,
    net: &GatewayNet,
) -> Result<(), GatewayError> {
    let url = url_of(t, &t.endpoints.enroll)?;
    let r = post_json(
        &url,
        serde_json::json!({
            "code": body.code,
            "code_verifier": body.code_verifier,
            "redirect_uri": body.redirect_uri,
            "client_id": body.client_id,
            "devicePubKey": body.device_pub_key,
            "deviceId": body.device_id,
        }),
        net,
    )
    .await?;
    if let Some(err) = classify(&r) {
        return Err(err);
    }
    Ok(())
}

pub struct ChallengeResult {
    pub nonce_id: String,
    pub nonce: String, // base64 of 32 raw bytes
    #[allow(dead_code)] // 与 TS `exp` 对齐
    pub exp: i64,
}

/// `challenge`。
pub async fn challenge(
    t: &GatewayTarget,
    device_id: &str,
    net: &GatewayNet,
) -> Result<ChallengeResult, GatewayError> {
    let url = url_of(t, &t.endpoints.challenge)?;
    let r = post_json(&url, serde_json::json!({ "deviceId": device_id }), net).await?;
    if let Some(err) = classify(&r) {
        return Err(err);
    }
    let Some(j) = &r.json else {
        return Err(GatewayError::new(
            GatewayErrorKind::Transient,
            "bad challenge response".into(),
            Some(r.status),
        ));
    };
    let (Some(nonce_id), Some(nonce)) = (
        j.get("nonceId").and_then(|v| v.as_str()),
        j.get("nonce").and_then(|v| v.as_str()),
    ) else {
        return Err(GatewayError::new(
            GatewayErrorKind::Transient,
            "bad challenge response".into(),
            Some(r.status),
        ));
    };
    if !is_ascii_token(nonce_id, 64) || !is_b64_bytes(nonce, 32) {
        return Err(GatewayError::new(
            GatewayErrorKind::Transient,
            "bad challenge response".into(),
            Some(r.status),
        ));
    }
    Ok(ChallengeResult {
        nonce_id: nonce_id.to_string(),
        nonce: nonce.to_string(),
        exp: j.get("exp").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

#[derive(Debug, Clone)]
pub struct DeviceCred {
    pub device_id: String,
    pub priv_key_b64: String,
}

/// `signedPost`：challenge → 签名 → POST。
async fn signed_post(
    t: &GatewayTarget,
    ep: &str,
    op: u8,
    dev: &DeviceCred,
    net: &GatewayNet,
) -> Result<RawResult, GatewayError> {
    let ch = challenge(t, &dev.device_id, net).await?;
    let nonce_buf = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &ch.nonce)
        .map_err(|_| {
        GatewayError::new(GatewayErrorKind::Transient, "bad nonce".into(), None)
    })?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let input = build_sign_input(op, &dev.device_id, &ch.nonce_id, &nonce_buf, ts)
        .map_err(|e| GatewayError::new(GatewayErrorKind::Transient, e, None))?;
    let sig = sign_request(&dev.priv_key_b64, &input)
        .map_err(|e| GatewayError::new(GatewayErrorKind::Transient, e, None))?;
    post_json(
        &url_of(t, ep)?,
        serde_json::json!({
            "deviceId": dev.device_id,
            "nonceId": ch.nonce_id,
            "nonce": ch.nonce,
            "ts": ts,
            "sig": sig,
        }),
        net,
    )
    .await
}

/// `fetchConfig`：签名拉订阅，返回 clash YAML 文本。
pub async fn fetch_config(
    t: &GatewayTarget,
    dev: &DeviceCred,
    net: &GatewayNet,
) -> Result<String, GatewayError> {
    let r = signed_post(t, &t.endpoints.config, OP_CONFIG, dev, net).await?;
    if let Some(err) = classify(&r) {
        return Err(err);
    }
    if !is_clash_config(&r.text) {
        return Err(GatewayError::new(
            GatewayErrorKind::Transient,
            "subscription is not a valid clash config".into(),
            Some(r.status),
        ));
    }
    Ok(r.text)
}

/// `revoke`。
pub async fn revoke(
    t: &GatewayTarget,
    dev: &DeviceCred,
    net: &GatewayNet,
) -> Result<(), GatewayError> {
    let r = signed_post(t, &t.endpoints.revoke, OP_REVOKE, dev, net).await?;
    if let Some(err) = classify(&r) {
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: fn() -> GatewayTarget = || GatewayTarget {
        gateway: "https://gw.front.com".into(),
        endpoints: GatewayEndpoints {
            enroll: "/enroll".into(),
            challenge: "/challenge".into(),
            config: "/config".into(),
            revoke: "/revoke".into(),
        },
    };

    #[test]
    fn url_of_joins_endpoint_to_origin() {
        let t = TARGET();
        assert_eq!(
            url_of(&t, "/config").unwrap(),
            "https://gw.front.com/config"
        );
    }

    #[test]
    fn url_of_refuses_host_escape() {
        let evil = GatewayTarget {
            gateway: "https://gw.front.com".into(),
            endpoints: GatewayEndpoints {
                enroll: "/e".into(),
                challenge: "/\\evil.example/c".into(),
                config: "/cfg".into(),
                revoke: "/r".into(),
            },
        };
        assert!(matches!(
            url_of(&evil, &evil.endpoints.challenge),
            Err(GatewayError {
                kind: GatewayErrorKind::Transient,
                ..
            })
        ));
    }

    #[test]
    fn classify_maps_status_and_markers() {
        let raw = |status, json| RawResult {
            status,
            json,
            text: String::new(),
        };
        assert_eq!(
            classify(&raw(410, None)).map(|e| e.kind),
            Some(GatewayErrorKind::Retired)
        );
        assert_eq!(
            classify(&raw(
                200,
                Some(serde_json::json!({"error": "gateway_retired"}))
            ))
            .map(|e| e.kind),
            Some(GatewayErrorKind::Retired)
        );
        assert_eq!(
            classify(&raw(403, Some(serde_json::json!({"error": "revoked"})))).map(|e| e.kind),
            Some(GatewayErrorKind::Revoked)
        );
        assert_eq!(
            classify(&raw(
                200,
                Some(serde_json::json!({"error": "device_revoked"}))
            ))
            .map(|e| e.kind),
            Some(GatewayErrorKind::Revoked)
        );
        assert_eq!(
            classify(&raw(503, None)).map(|e| e.kind),
            Some(GatewayErrorKind::Transient)
        );
        assert!(classify(&raw(200, Some(serde_json::json!({"ok": true})))).is_none());
    }

    #[test]
    fn unreachable_codes_are_detected() {
        for e in [
            "getaddrinfo ENOTFOUND gw.front.com",
            "connect ECONNREFUSED",
            "certificate has expired CERT_HAS_EXPIRED",
            "ERR_TLS_CERT_ALTNAME_INVALID",
            "SELF_SIGNED_CERT_IN_CHAIN",
        ] {
            assert!(is_unreachable(e), "{e}");
        }
        assert!(!is_unreachable("Request timed out"));
    }

    #[test]
    fn ascii_token_and_b64_bytes() {
        assert!(is_ascii_token("N1", 64));
        assert!(is_ascii_token(&"x".repeat(64), 64));
        assert!(!is_ascii_token("bad\nid", 64));
        assert!(!is_ascii_token("", 64));
        assert!(!is_ascii_token(&"x".repeat(65), 64));

        let b32 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, vec![1u8; 32]);
        assert!(is_b64_bytes(&b32, 32));
        assert!(!is_b64_bytes("not base64 !!!", 32));
        assert!(!is_b64_bytes(
            &base64::Engine::encode(&base64::engine::general_purpose::STANDARD, vec![1u8; 16],),
            32
        ));
    }

    #[test]
    fn is_clash_config_accepts_proxies_or_providers() {
        let clash = "proxies:\n  - {name: a, type: ss, server: 1.1.1.1, port: 8388, cipher: aes-128-gcm, password: x}\n";
        assert!(is_clash_config(clash));
        assert!(is_clash_config("proxy-providers:\n  p:\n    type: http\n"));
        assert!(!is_clash_config("just text"));
        assert!(!is_clash_config(""));
    }

    #[test]
    fn is_clash_config_rejects_null_proxies() {
        // 对照 TS `Boolean(obj['proxies'] || obj['proxy-providers'])`：
        // `proxies: null` 是 falsy，不应被接受。
        assert!(!is_clash_config("proxies: null\n"));
        assert!(!is_clash_config("proxy-providers: null\n"));
        assert!(is_clash_config("proxies:\n  - {name: a}\n"));
    }
}

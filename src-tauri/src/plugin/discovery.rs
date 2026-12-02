//! `/.well-known/cpx-gateway` 发现，语义对照 `src/main/resolve/plugin/discovery.ts`。

use serde_json::Value;

use super::gateway::{GatewayEndpoints, GatewayTarget};
use super::gateway_url::{is_valid_endpoint_path, parse_gateway_origin};
use super::http_client::{Method, PluginRequestOptions, request_once};

const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Default)]
pub struct DiscoverOpts {
    pub timeout: u64,
    pub proxy: Option<(String, u16)>,
}

fn fail(msg: &str) -> String {
    format!("Invalid gateway discovery: {msg}")
}

fn assert_https_origin(v: &Value, where_: &str) -> Result<String, String> {
    let s = v
        .as_str()
        .ok_or_else(|| fail(&format!("{where_} must be a public https origin")))?;
    parse_gateway_origin(s).ok_or_else(|| {
        fail(&format!(
            "{where_} must be a public https origin with no path/query/fragment/userinfo"
        ))
    })
}

fn assert_rel_path(v: &Value, where_: &str) -> Result<String, String> {
    let s = v
        .as_str()
        .ok_or_else(|| fail(&format!("{where_} must be a string")))?;
    if !is_valid_endpoint_path(s) {
        return Err(fail(&format!(
            "{where_} must be a relative path starting with \"/\" (no scheme/host/query/fragment)"
        )));
    }
    Ok(s.to_string())
}

/// `parseWellKnown`：解析并校验发现响应（纯逻辑，便于单测）。
pub fn parse_well_known(body: &str) -> Result<GatewayTarget, String> {
    let raw: Value = serde_json::from_str(body).map_err(|_| fail("not valid JSON"))?;
    if !raw.is_object() {
        return Err(fail("must be an object"));
    }
    if raw.get("spec").and_then(|v| v.as_str()) != Some("cpx-plugin/2") {
        return Err(fail("spec must be \"cpx-plugin/2\""));
    }
    let gateway = assert_https_origin(raw.get("gateway").unwrap_or(&Value::Null), "gateway")?;
    let endpoints = raw.get("endpoints").and_then(|v| v.as_object());
    let Some(e) = endpoints else {
        return Err(fail("endpoints required"));
    };
    let get = |k: &str| e.get(k).cloned().unwrap_or(Value::Null);
    Ok(GatewayTarget {
        gateway,
        endpoints: GatewayEndpoints {
            enroll: assert_rel_path(&get("enroll"), "endpoints.enroll")?,
            challenge: assert_rel_path(&get("challenge"), "endpoints.challenge")?,
            config: assert_rel_path(&get("config"), "endpoints.config")?,
            revoke: assert_rel_path(&get("revoke"), "endpoints.revoke")?,
        },
    })
}

/// `discoverGateway`：请求 `https://{loginUrl.host}/.well-known/cpx-gateway`。
pub async fn discover_gateway(
    login_url: &str,
    opts: &DiscoverOpts,
) -> Result<GatewayTarget, String> {
    let u = url::Url::parse(login_url).map_err(|_| fail("invalid loginUrl"))?;
    let host = u
        .host_str()
        .ok_or_else(|| fail("invalid loginUrl"))?
        .to_string();
    let url = format!("https://{host}/.well-known/cpx-gateway");
    let res = request_once(
        &url,
        &PluginRequestOptions {
            method: Method::Get,
            timeout_ms: opts.timeout,
            max_bytes: MAX_BYTES,
            proxy: opts.proxy.clone(),
            guard_dns: opts.proxy.is_none(),
            ..Default::default()
        },
    )
    .await?;

    if res.status < 200 || res.status >= 300 {
        return Err(format!("Discovery failed: status {}", res.status));
    }
    parse_well_known(&res.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = r#"{
        "spec": "cpx-plugin/2",
        "gateway": "https://gw.front.com",
        "endpoints": { "enroll": "/enroll", "challenge": "/challenge", "config": "/config", "revoke": "/revoke" }
    }"#;

    fn with(over: &str) -> String {
        let mut v: Value = serde_json::from_str(OK).unwrap();
        let o: Value = serde_json::from_str(over).unwrap();
        if let (Some(a), Some(b)) = (v.as_object_mut(), o.as_object()) {
            for (k, val) in b {
                a.insert(k.clone(), val.clone());
            }
        }
        v.to_string()
    }

    #[test]
    fn parses_valid_well_known() {
        let t = parse_well_known(OK).unwrap();
        assert_eq!(t.gateway, "https://gw.front.com");
        assert_eq!(t.endpoints.config, "/config");
    }

    #[test]
    fn rejects_bad_gateway() {
        for g in [
            r#"{"gateway": "http://gw.front.com"}"#,
            r#"{"gateway": "https://gw.front.com/base"}"#,
            r#"{"gateway": "https://gw.front.com/?x=1"}"#,
            r#"{"gateway": "https://127.0.0.1"}"#,
            r#"{"gateway": "https://localhost"}"#,
            r#"{"gateway": "https://gw.localhost"}"#,
            r#"{"gateway": "https://u:p@gw.front.com"}"#,
        ] {
            assert!(parse_well_known(&with(g)).is_err(), "{g}");
        }
    }

    #[test]
    fn rejects_bad_endpoints() {
        let abs = r#"{"endpoints": {"config": "https://evil.com/c"}}"#;
        assert!(parse_well_known(&with(abs)).is_err());
        let rel = r#"{"endpoints": {"config": "config"}}"#;
        assert!(parse_well_known(&with(rel)).is_err());
    }

    #[test]
    fn rejects_wrong_spec_and_bad_json() {
        assert!(parse_well_known(&with(r#"{"spec": "cpx-plugin/1"}"#)).is_err());
        assert!(parse_well_known("nope").is_err());
        assert!(parse_well_known("\"str\"").is_err());
    }

    #[test]
    fn rejects_missing_endpoints() {
        let no_ep = r#"{"spec":"cpx-plugin/2","gateway":"https://gw.front.com"}"#;
        assert!(parse_well_known(no_ep).is_err());
    }
}

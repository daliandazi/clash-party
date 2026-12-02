//! .cpx 描述符解析，语义对照 `src/main/resolve/plugin/descriptor.ts`。

use serde_json::Value;

use super::net_guard::is_forbidden_host;

const ICON_MAX_LEN: usize = 64 * 1024;
const ICON_PREFIXES: [&str; 3] = [
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
];

/// 与 `IPluginDescriptor` 一致（TS 里返回原始 object，这里用结构化字段）。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginDescriptor {
    pub login_url: String,
    pub provider_name: String,
    pub provider_icon: Option<String>,
    pub provider_site: Option<String>,
    pub spec: String,
}

fn fail(msg: &str) -> String {
    format!("Invalid plugin descriptor: {msg}")
}

fn is_object(v: &Value) -> bool {
    v.is_object()
}

fn assert_only_keys(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    where_: &str,
) -> Result<(), String> {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(fail(&format!("unexpected field \"{k}\" in {where_}")));
        }
    }
    Ok(())
}

fn validate_icon(icon: &Value) -> Result<(), String> {
    let Value::String(s) = icon else {
        return Err(fail("provider.icon must be a string"));
    };
    if s.len() > ICON_MAX_LEN {
        return Err(fail("provider.icon too large"));
    }
    if !ICON_PREFIXES.iter().any(|p| s.starts_with(p)) {
        return Err(fail(
            "provider.icon must be a small png/jpeg/webp data uri (no svg, no external url)",
        ));
    }
    Ok(())
}

fn assert_https_url(v: &Value, where_: &str) -> Result<String, String> {
    let Value::String(s) = v else {
        return Err(fail(&format!("{where_} must be a string")));
    };
    let u = url::Url::parse(s).map_err(|_| fail(&format!("{where_} must be a valid URL")))?;
    if u.scheme() != "https" {
        return Err(fail(&format!("{where_} must be https")));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(fail(&format!("{where_} must not contain userinfo")));
    }
    let Some(host) = u.host_str() else {
        return Err(fail(&format!("{where_} must be a valid URL")));
    };
    if is_forbidden_host(host) {
        return Err(fail(&format!("{where_} must be a public host")));
    }
    Ok(s.clone())
}

/// `parseDescriptor`：校验并返回描述符字段。错误信息与 TS 一致。
pub fn parse_descriptor(json_text: &str) -> Result<PluginDescriptor, String> {
    let raw: Value = serde_json::from_str(json_text).map_err(|_| fail("not valid JSON"))?;
    if !is_object(&raw) {
        return Err(fail("must be an object"));
    }
    let obj = raw.as_object().unwrap();

    if obj.get("magic").and_then(|v| v.as_str()) != Some("CPXF") {
        return Err(fail("magic must be \"CPXF\""));
    }
    match obj.get("v").and_then(|v| v.as_i64()) {
        Some(1) => {
            return Err(
                "Plugin file format is outdated (v1); please obtain the new file from your provider"
                    .to_string(),
            );
        }
        Some(2) => {}
        _ => return Err(fail("v must be 2")),
    }
    if obj.get("spec").and_then(|v| v.as_str()) != Some("cpx-plugin/2") {
        return Err(fail("spec must be \"cpx-plugin/2\""));
    }
    assert_only_keys(
        obj,
        &["magic", "v", "spec", "loginUrl", "provider"],
        "descriptor",
    )?;

    let login_url = assert_https_url(obj.get("loginUrl").unwrap_or(&Value::Null), "loginUrl")?;
    let lu = url::Url::parse(&login_url).map_err(|_| fail("loginUrl must be a valid URL"))?;
    if lu.query().is_some() || lu.fragment().is_some() {
        return Err(fail("loginUrl must not contain query or fragment"));
    }

    let provider = obj.get("provider").unwrap_or(&Value::Null);
    if !is_object(provider) {
        return Err(fail("provider must be an object"));
    }
    let provider = provider.as_object().unwrap();
    assert_only_keys(provider, &["name", "icon", "site"], "provider")?;

    let name = provider
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| fail("provider.name required"))?;

    if let Some(icon) = provider
        .get("icon")
        .or(Some(&Value::Null))
        .filter(|v| !v.is_null())
    {
        validate_icon(icon)?;
    }

    let site = match provider.get("site") {
        Some(s) if !s.is_null() => Some(assert_https_url(s, "provider.site")?),
        _ => None,
    };

    Ok(PluginDescriptor {
        login_url,
        provider_name: name.to_string(),
        provider_icon: provider
            .get("icon")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        provider_site: site,
        spec: "cpx-plugin/2".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "data:image/png;base64,iVBOR";
    fn file(over: serde_json::Value) -> String {
        let mut m = serde_json::json!({
            "magic": "CPXF",
            "v": 2,
            "spec": "cpx-plugin/2",
            "loginUrl": "https://panel.xx.com/oauth/authorize",
            "provider": { "name": "XX", "icon": PNG, "site": "https://xx.com" }
        });
        if let (Some(o), Some(ov)) = (m.as_object_mut(), over.as_object()) {
            for (k, v) in ov {
                o.insert(k.clone(), v.clone());
            }
        }
        m.to_string()
    }

    #[test]
    fn accepts_valid_descriptor() {
        let d = parse_descriptor(&file(serde_json::json!({}))).unwrap();
        assert_eq!(d.login_url, "https://panel.xx.com/oauth/authorize");
        assert_eq!(d.provider_name, "XX");
    }

    #[test]
    fn rejects_invalid_descriptors() {
        let cases = vec![
            file(serde_json::json!({"loginUrl": "http://panel.xx.com/a"})),
            file(serde_json::json!({"loginUrl": "https://panel.xx.com/a?x=1"})),
            file(serde_json::json!({"loginUrl": "https://panel.xx.com/a#f"})),
            file(serde_json::json!({"loginUrl": "https://127.0.0.1/oauth"})),
            file(serde_json::json!({"loginUrl": "https://10.0.0.5/oauth"})),
            file(serde_json::json!({"loginUrl": "https://[::1]/oauth"})),
            file(serde_json::json!({"loginUrl": "https://localhost/oauth"})),
            file(serde_json::json!({"loginUrl": "https://foo.localhost/oauth"})),
            file(serde_json::json!({"loginUrl": "https://localhost./oauth"})),
            file(serde_json::json!({"loginUrl": "https://u:p@panel.xx.com/oauth"})),
            file(serde_json::json!({"provider": {"name": "X", "site": "https://192.168.1.1"}})),
            file(serde_json::json!({"extra": 1})),
            file(
                serde_json::json!({"provider": {"name": "X", "icon": "data:image/svg+xml,<svg/>"}}),
            ),
            file(serde_json::json!({"provider": {"name": "X", "icon": "https://x.com/a.png"}})),
            file(serde_json::json!({"spec": "cpx-plugin/1"})),
            file(serde_json::json!({"magic": "OOPS"})),
            file(serde_json::json!({"provider": {"name": "X", "extra": 1}})),
            file(serde_json::json!({"provider": {"name": ""}})),
        ];
        for c in cases {
            assert!(parse_descriptor(&c).is_err(), "{c}");
        }
    }

    #[test]
    fn rejects_oversized_icon() {
        let big = format!("data:image/png;base64,{}", "A".repeat(64 * 1024 + 1));
        let c = file(serde_json::json!({"provider": {"name": "X", "icon": big}}));
        assert!(parse_descriptor(&c).is_err());
    }

    #[test]
    fn gives_specific_v1_error() {
        let e = parse_descriptor(r#"{"magic":"CPXF","v":1}"#).unwrap_err();
        assert!(e.contains("v1"), "{e}");
    }

    #[test]
    fn rejects_invalid_json_and_non_object() {
        assert!(parse_descriptor("{not json").is_err());
        assert!(parse_descriptor("\"just a string\"").is_err());
    }
}

//! 远程 `.cpx` 文件下载，语义对照 `src/main/resolve/plugin/remote.ts`。

use super::constants::MAX_PLUGIN_FILE_BYTES;
use super::http_client::{Method, PluginRequestOptions, request_once};
use super::net_guard::is_forbidden_host;

/// `parseDownloadUrl`：校验下载 URL（纯逻辑，可单测）。
/// 供 `fetchRemotePlugin` / deeplink 安装流程使用。
#[allow(dead_code)]
pub fn parse_download_url(url: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(url).map_err(|_| "Invalid plugin URL".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Plugin URL must use https".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Plugin URL must not contain userinfo".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("Plugin URL must not contain a fragment".to_string());
    }
    if let Some(host) = parsed.host_str()
        && is_forbidden_host(host)
    {
        return Err("Plugin URL must use a public host".to_string());
    }
    Ok(parsed)
}

/// `fetchRemotePlugin`：下载远程 `.cpx` 并返回其 base64 内容。
/// `plugin_use_proxy`/`timeout`/`mixed_port` 由调用方（index）读 app config 后传入，
/// 与 TS 从 `getAppConfig` / `getControledMihomoConfig` 读取一致。
#[allow(dead_code)]
pub async fn fetch_remote_plugin(
    url: &str,
    timeout: u64,
    plugin_use_proxy: bool,
    mixed_port: u16,
) -> Result<String, String> {
    let parsed = parse_download_url(url)?;
    let proxy = if plugin_use_proxy {
        Some(("127.0.0.1".to_string(), mixed_port))
    } else {
        None
    };

    let res = request_once(
        parsed.as_str(),
        &PluginRequestOptions {
            method: Method::Get,
            headers: [(
                "Accept".to_string(),
                "application/json, application/octet-stream".to_string(),
            )]
            .into_iter()
            .collect(),
            timeout_ms: timeout,
            max_bytes: MAX_PLUGIN_FILE_BYTES,
            proxy: proxy.clone(),
            guard_dns: proxy.is_none(),
            ..Default::default()
        },
    )
    .await?;

    if res.status < 200 || res.status >= 300 {
        return Err(format!("Plugin download failed (status {})", res.status));
    }
    // body 已是 UTF-8 文本；转 base64（对照 Buffer.from(body,'utf-8').toString('base64')）
    Ok(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        res.body.as_bytes(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_url() {
        let u = parse_download_url("https://provider.example/app.cpx?channel=stable").unwrap();
        assert_eq!(u.scheme(), "https");
    }

    #[test]
    fn rejects_unsafe_urls() {
        for u in [
            "http://provider.example/app.cpx",
            "https://user:password@provider.example/app.cpx",
            "https://localhost/app.cpx",
            "https://127.0.0.1/app.cpx",
            "https://provider.example/app.cpx#fragment",
            "not a url",
        ] {
            assert!(parse_download_url(u).is_err(), "{u}");
        }
    }
}

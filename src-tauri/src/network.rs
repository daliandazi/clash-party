//! 网络相关（L3 part D）：fetchIPInfo / measureLatency / getImageDataURL。
//!
//! 对照 node-backend `handlers.ts` 的 fetchIPInfo/measureLatency（直连，无代理）
//! 与 `src/main/utils/image.ts` 的 getImageDataURL（走混合端口代理）。

use tauri::{AppHandle, Runtime};

const DEFAULT_MIXED_PORT: u16 = 7890;

async fn mixed_port<R: Runtime>(app: &AppHandle<R>) -> u16 {
    crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .map(|c| {
            c.get("mixed-port")
                .and_then(|v| v.as_u64())
                .unwrap_or(DEFAULT_MIXED_PORT as u64) as u16
        })
        .unwrap_or(DEFAULT_MIXED_PORT)
}

/// 直连 client（不对系统代理）。
fn direct_client(timeout: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout))
        .no_proxy()
        .build()
        .map_err(|e| format!("build http client: {e}"))
}

/// 代理 client（走混合端口，对照 image.ts 的 `proxy: { host, port }`）。
fn proxy_client(mixed_port: u16) -> Result<reqwest::Client, String> {
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
        .map_err(|e| format!("build proxy: {e}"))?;
    reqwest::Client::builder()
        .proxy(proxy)
        .build()
        .map_err(|e| format!("build http client: {e}"))
}

/// 混合端口为 0 时直连，否则走代理（对照 image.ts 的 `port !== 0`）。
fn uses_proxy(port: u16) -> bool {
    port != 0
}

/// `fetchIPInfo(url)`：GET url（json，直连），返回解析后的 JSON。
pub async fn fetch_ip_info<R: Runtime>(
    app: &AppHandle<R>,
    url: String,
) -> Result<serde_json::Value, String> {
    let _ = app;
    let client = direct_client(10)?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("request failed: HTTP {status}"));
    }
    resp.json::<serde_json::Value>()
        .await
        .map_err(|e| format!("parse json: {e}"))
}

/// `measureLatency(url)`：GET url（text，直连），返回耗时毫秒；失败返回 null。
pub async fn measure_latency<R: Runtime>(
    app: &AppHandle<R>,
    url: String,
) -> Result<Option<u64>, String> {
    let _ = app;
    let client = direct_client(5)?;
    let start = std::time::Instant::now();
    match client.get(&url).send().await {
        Ok(resp) => {
            let _ = resp.bytes().await;
            Ok(Some(start.elapsed().as_millis() as u64))
        }
        Err(_) => Ok(None),
    }
}

/// `getImageDataURL(url)`：GET url（混合端口为 0 时直连，否则走混合端口代理），返回 data URL。
pub async fn get_image_data_url<R: Runtime>(
    app: &AppHandle<R>,
    url: String,
) -> Result<String, String> {
    let port = mixed_port(app).await;
    // 对照 TS `...(port !== 0 && { proxy })`：端口为 0 时直连，避免连接 127.0.0.1:0 失败。
    let client = if uses_proxy(port) {
        proxy_client(port)?
    } else {
        direct_client(10)?
    };
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;
    let status = resp.status();
    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| format!("read body: {e}"))?;
    if !status.is_success() {
        return Err(format!("request failed: HTTP {status}"));
    }
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn fetch_ip_info_cmd<R: Runtime>(
    app: AppHandle<R>,
    url: String,
) -> Result<serde_json::Value, String> {
    fetch_ip_info(&app, url).await
}

#[tauri::command]
pub async fn measure_latency_cmd<R: Runtime>(
    app: AppHandle<R>,
    url: String,
) -> Result<Option<u64>, String> {
    measure_latency(&app, url).await
}

#[tauri::command]
pub async fn get_image_data_url_cmd<R: Runtime>(
    app: AppHandle<R>,
    url: String,
) -> Result<String, String> {
    get_image_data_url(&app, url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_port_zero_means_direct() {
        // 对照 image.ts：端口 0 时不给 client 加 proxy。
        assert!(!uses_proxy(0));
        assert!(uses_proxy(7890));
    }
}

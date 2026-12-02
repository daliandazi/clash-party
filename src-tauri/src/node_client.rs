//! Rust → node-backend：在配置/内核逻辑迁完前，托盘等 UI 通过 HTTP 调 node 的
//! `POST /api/invoke/:channel`，并订阅 `ws://127.0.0.1:{port}/ws/events` 拿事件。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use tauri::{AppHandle, Runtime};
use tokio_tungstenite::tungstenite::Message;

const INVOKE_TIMEOUT: Duration = Duration::from_secs(15);
const WS_RETRY_DELAY: Duration = Duration::from_secs(2);
/// 影响托盘的频道收到后防抖重建菜单的延迟。
const TRAY_DEBOUNCE_MS: u64 = 300;
/// WS 连接失败后的重连间隔；node 侧握手不可用时避免频繁重试。
const WS_RETRY_DELAY_AFTER_FAILURE: Duration = Duration::from_secs(30);

/// 托盘刷新防抖：窗口内只排一次刷新。
static TRAY_REFRESH_PENDING: AtomicBool = AtomicBool::new(false);

static REQWEST_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();

fn http_client() -> &'static reqwest::Client {
    REQWEST_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(INVOKE_TIMEOUT)
            // 只连本机 node-backend，不能走系统代理（代理就是我们自己）
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

async fn wait_port() -> Result<u16, String> {
    for _ in 0..50 {
        if let Some(port) = crate::sidecar::get_port() {
            return Ok(port);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("Node backend port not available after 10s".into())
}

/// 调用 node-backend 的 `POST /api/invoke/{channel}`，body `{"args": [...]}`。
/// 响应 `{"result": x}` 返回 x；`{"invokeError": e}` 返回 Err(e)。
pub async fn invoke(channel: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    if channel.is_empty() || !channel.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("invalid node channel: {channel:?}"));
    }
    let port = wait_port().await?;
    let url = format!("http://127.0.0.1:{port}/api/invoke/{channel}");
    let body = serde_json::json!({ "args": args });
    let resp = http_client()
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("node invoke {channel}: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("node invoke {channel}: {e}"))?;

    if let Some(err) = json.get("invokeError").and_then(|e| e.as_str()) {
        return Err(err.to_string());
    }
    if !status.is_success() {
        let msg = json
            .get("invokeError")
            .and_then(|e| e.as_str())
            .unwrap_or("unknown error");
        return Err(msg.to_string());
    }
    unwrap_result(json)
}

/// node 的 registerHandlers 会把 handler 抛出的异常包装成 `{result: {invokeError}}`
/// 以 200 返回（前端 ipc.ts 的 checkIpcError 处理同一格式），这里同样拆开。
fn unwrap_result(json: serde_json::Value) -> Result<serde_json::Value, String> {
    let result = json
        .get("result")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    if let Some(err) = result.get("invokeError") {
        return Err(err
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| err.to_string()));
    }
    Ok(result)
}

/// 订阅 node 的 `/ws/events`。收到影响托盘的 channel 时防抖 300ms 重建托盘菜单并刷新图标。
///
/// bun 编译的 node-backend 把事件 WS 放在单独端口（`__WS_PORT__`，见 sidecar）。
pub fn subscribe_events<R: Runtime>(app: AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        loop {
            let port = match wait_port()
                .await
                .map(|p| crate::sidecar::get_ws_port().unwrap_or(p))
            {
                Ok(p) => p,
                Err(e) => {
                    log::warn!("{e}; retrying ws in 2s");
                    tokio::time::sleep(WS_RETRY_DELAY).await;
                    continue;
                }
            };
            match connect_ws_loop(&app, port).await {
                Ok(()) => {
                    log::warn!("node ws closed; reconnecting in 2s");
                }
                Err(e) => {
                    log::debug!("node ws error: {e}; reconnecting in 30s");
                    tokio::time::sleep(WS_RETRY_DELAY_AFTER_FAILURE).await;
                    continue;
                }
            }
            tokio::time::sleep(WS_RETRY_DELAY).await;
        }
    });
}

fn affects_tray(channel: &str) -> bool {
    matches!(
        channel,
        "appConfigUpdated"
            | "controledMihomoConfigUpdated"
            | "profileConfigUpdated"
            | "groupsUpdated"
    )
}

async fn connect_ws_loop<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    let url = format!("ws://127.0.0.1:{port}/ws/events");
    log::debug!("connecting node ws {url}");
    let (mut ws, _) = tokio::time::timeout(INVOKE_TIMEOUT, tokio_tungstenite::connect_async(&url))
        .await
        .map_err(|_| format!("connect {url} timed out"))?
        .map_err(|e| e.to_string())?;
    log::info!("subscribed to node ws events at {url}");

    while let Some(msg) = ws.next().await {
        let msg = match msg {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(_)) => break,
            Ok(_) => continue,
            Err(e) => {
                log::warn!("node ws read error: {e}");
                break;
            }
        };
        let parsed: serde_json::Value = match serde_json::from_str(&msg) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let channel = parsed
            .get("channel")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        if affects_tray(&channel) && !TRAY_REFRESH_PENDING.swap(true, Ordering::AcqRel) {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(TRAY_DEBOUNCE_MS)).await;
                // 先清标志再刷新：刷新期间到达的事件会再排一次
                TRAY_REFRESH_PENDING.store(false, Ordering::Release);
                crate::tray::rebuild_tray_menu(&app);
                crate::tray::refresh_tray_icon(&app);
            });
        }
        // 注意：node 事件仍由前端自己通过 WS 接收，Rust 不转发。
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unwraps_result_and_wrapped_handler_errors() {
        assert_eq!(unwrap_result(json!({"result": [1, 2]})), Ok(json!([1, 2])));
        assert_eq!(unwrap_result(json!({})), Ok(serde_json::Value::Null));
        assert_eq!(
            unwrap_result(json!({"result": {"invokeError": "boom"}})),
            Err("boom".to_string())
        );
        // 普通对象结果不受影响
        assert_eq!(
            unwrap_result(json!({"result": {"mode": "rule"}})),
            Ok(json!({"mode": "rule"}))
        );
    }
}

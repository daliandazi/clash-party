//! Rust → node-backend 的反向通道（阶段 4）。
//!
//! Rust 在 127.0.0.1 上起一个只接受本机连接的 HTTP 服务（随机端口 + 随机 token），
//! 经环境变量 `RUST_BRIDGE_PORT`、`RUST_BRIDGE_TOKEN` 传给 node-backend。node 侧
//! `rust-bridge.ts` 调 `POST /invoke/{command}`（header `X-Bridge-Token` 带 token）。
//! 这样 Node 内部调用 `triggerSysProxy` 等系统状态操作时统一走 Rust 实现，保证同一
//! 时刻只有一份实现在改系统状态。

use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Runtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// 绑定 127.0.0.1 的 host-port；port == 0 表示让 OS 分配。
const HOST: &str = "127.0.0.1";
/// 请求上限：bridge 只传几个参数，1 MiB 足够，防止异常请求占满内存。
const MAX_REQUEST_BYTES: usize = 1 << 20;

/// 生成随机 token（16 字节 hex）。
fn generate_token() -> String {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        // getrandom 不可用（极少见）时回退到时间戳，仍能保证基本隔离
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        buf.iter_mut()
            .enumerate()
            .for_each(|(i, b)| *b = (nanos >> (i * 8)) as u8);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// 启动反向 HTTP server，返回 (port, token)。
pub async fn start<R: Runtime>(app: AppHandle<R>) -> Result<(u16, String), String> {
    let token = generate_token();
    let listener = TcpListener::bind((HOST, 0))
        .await
        .map_err(|e| format!("bind rust-bridge: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();

    let token_for_server = token.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, addr)) = listener.accept().await else {
                continue;
            };
            // 只接受本机连接
            if !addr.ip().is_loopback() {
                let _ = stream.shutdown().await;
                continue;
            }
            let token_for_check = token_for_server.clone();
            let app_for_dispatch = app.clone();
            tokio::spawn(async move {
                if let Err(e) =
                    handle_connection(&mut stream, &token_for_check, &app_for_dispatch).await
                {
                    log::warn!("rust-bridge error: {e}");
                }
            });
        }
    });

    log::info!("rust-bridge listening on {HOST}:{port}");
    Ok((port, token))
}

async fn handle_connection<R: Runtime>(
    stream: &mut tokio::net::TcpStream,
    token: &str,
    app: &AppHandle<R>,
) -> Result<(), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let total = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("read: {e}"))?;
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_REQUEST_BYTES {
                return Err("request too large".to_string());
            }
            // 读到 \r\n\r\n 后请求头结束；再读 Content-Length 指定的 body。
            if let Some(header_end) = find_header_end(&buf) {
                let body_len = content_length(&buf[..header_end]);
                if buf.len() >= header_end + 4 + body_len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "request read timed out".to_string())?;
    total?;

    let header_end =
        find_header_end(&buf).ok_or_else(|| "malformed request (no header end)".to_string())?;
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let (method, path) = parse_request_line(&head)?;

    // token 校验
    let provided_token = header_value(&head, "x-bridge-token");
    if provided_token.as_deref() != Some(token) {
        log::warn!("rust-bridge rejected request with bad token");
        return respond(stream, 403, "Forbidden").await;
    }

    if method != "POST" {
        return respond(stream, 405, "Method Not Allowed").await;
    }

    // 路径形式 /invoke/{command}
    let Some(command) = path.strip_prefix("/invoke/") else {
        return respond(stream, 404, "Not Found").await;
    };
    let command = command.trim_end_matches('/');

    let body = &buf[header_end + 4..];
    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(body).unwrap_or(Value::Null)
    };

    match dispatch(app, command, args).await {
        Ok(result) => {
            let body = serde_json::json!({ "result": result }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .await
                .map_err(|e| format!("write: {e}"))?;
        }
        Err(e) => {
            let body = serde_json::json!({ "invokeError": e }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .await
                .map_err(|e| format!("write: {e}"))?;
        }
    }
    let _ = stream.shutdown().await;
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_request_line(text: &str) -> Result<(String, String), String> {
    let first_line = text.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    Ok((method, path))
}

fn content_length(headers: &[u8]) -> usize {
    header_value(&String::from_utf8_lossy(headers), "content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
}

fn header_value(headers: &str, name: &str) -> Option<String> {
    let name_lower = name.to_ascii_lowercase();
    for line in headers.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().to_ascii_lowercase() == name_lower
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

async fn respond(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    reason: &str,
) -> Result<(), String> {
    let body = "{}\n".to_string();
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream
        .write_all(response.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let _ = stream.shutdown().await;
    Ok(())
}

/// 分发给具体 Rust 实现。
async fn dispatch<R: Runtime>(
    _app: &AppHandle<R>,
    command: &str,
    args: Value,
) -> Result<Value, String> {
    log::debug!("rust-bridge invoke {command} {args}");
    let args = match args.as_array() {
        Some(a) => a,
        None => return Err("args must be an array".to_string()),
    };
    match command {
        "trigger_sys_proxy" => {
            let enable = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let force = args.get(1).and_then(|a| a.as_bool()).unwrap_or(false);
            // 退出清理会传 helperTimeout（ms），必须有界，否则会卡住 node 的退出
            let helper_timeout = args
                .get(2)
                .and_then(|a| a.as_u64())
                .map(std::time::Duration::from_millis);
            let data_dir = crate::paths::data_dir(_app)?;
            crate::sysproxy::trigger_sys_proxy(data_dir, enable, force, helper_timeout).await?;
            Ok(Value::Null)
        }
        "start_pac_server" => {
            let data_dir = crate::paths::data_dir(_app)?;
            crate::pac::start(&data_dir).await?;
            Ok(Value::Null)
        }
        "stop_pac_server" => {
            crate::pac::stop();
            Ok(Value::Null)
        }
        _ => Err(format!("unknown rust bridge command: {command}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_header_end() {
        assert_eq!(
            find_header_end(b"GET / HTTP/1.1\r\nHost: x\r\n\r\nbody"),
            Some(23)
        );
        assert_eq!(find_header_end(b"no end"), None);
    }

    #[test]
    fn parses_request_line() {
        let (method, path) = parse_request_line("POST /invoke/x HTTP/1.1\r\nA: b\r\n\r\n").unwrap();
        assert_eq!(method, "POST");
        assert_eq!(path, "/invoke/x");
    }

    #[test]
    fn reads_headers_and_content_length() {
        let headers = "Host: x\r\nX-Bridge-Token: abc\r\nContent-Length: 5\r\n";
        assert_eq!(
            header_value(headers, "X-Bridge-Token").as_deref(),
            Some("abc")
        );
        assert_eq!(
            header_value(headers, "content-length").as_deref(),
            Some("5")
        );
        assert_eq!(content_length(headers.as_bytes()), 5);
    }

    #[test]
    fn generates_nonempty_hex_token() {
        let t = generate_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
    }
}

//! PAC 服务（阶段 4a）。
//!
//! 行为对照 `src/main/resolve/server.ts`：只在 `sysProxy.mode == "auto"` 时启动一个
//! 最小 HTTP 服务，任何请求都返回 `Content-Type: application/x-ns-proxy-autoconfig`
//! 和脚本内容。端口从 10000 起找第一个可用端口，绑定地址是 `sysProxy.host` 或
//! `127.0.0.1`。默认脚本与 `resolve/server.ts` 一致，`%mixed-port%` 替换成实际端口。

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Mutex;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::app_config::{self, AppConfig};

/// 与 `resolve/server.ts` 的 `defaultPacScript` 一致。
const DEFAULT_PAC_SCRIPT: &str = r#"
function FindProxyForURL(url, host) {
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT;";
}
"#;

/// 把脚本里的 `%mixed-port%` 占位符替换成实际端口。
pub fn build_pac_script(script: &str, port: u16) -> String {
    script.replace("%mixed-port%", &port.to_string())
}

struct PacState {
    port: u16,
    /// 持有 listener 保持存活；drop 即关闭。
    #[allow(dead_code)]
    shutdown: tokio::sync::oneshot::Sender<()>,
}

static PAC_STATE: Mutex<Option<PacState>> = Mutex::new(None);

/// 当前 PAC 监听端口；未启动返回 None。
pub fn port() -> Option<u16> {
    PAC_STATE
        .lock()
        .ok()
        .and_then(|s| s.as_ref().map(|s| s.port))
}

fn sys_proxy_host(config: &AppConfig) -> String {
    config
        .sys_proxy
        .host
        .clone()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

/// 从 10000 起绑定第一个可用端口并直接返回 listener（不先探测再重绑，避免端口被抢）。
async fn bind_available(start: u16, host: &str) -> Result<(TcpListener, u16), String> {
    for p in start..=65535 {
        let addr: SocketAddr = format!("{host}:{p}")
            .parse()
            .map_err(|e| format!("invalid pac host {host:?}: {e}"))?;
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => return Ok((listener, p)),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
            // 地址不可用（EADDRNOTAVAIL / ENOTFOUND）交给上方绑定阶段报错后向上抛。
            Err(e) => return Err(format!("bind pac {addr}: {e}")),
        }
    }
    Err("no available pac port".into())
}

/// 启动 PAC 服务。只在 `mode == "auto"` 时生效；其余情况 no-op（与 `startPacServer` 一致）。
pub async fn start(data_dir: &Path) -> Result<(), String> {
    stop();

    let config = app_config::read_app_config(&crate::paths::app_config_path(data_dir));
    if config.sys_proxy_mode() != "auto" {
        return Ok(());
    }

    let host = sys_proxy_host(&config);
    let script = build_pac_script(
        config
            .sys_proxy
            .pac_script
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_PAC_SCRIPT),
        app_config::read_mihomo_config(&data_dir.join("mihomo.yaml")).mixed_port(),
    );

    let (listener, port) = bind_available(10000, &host).await?;

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let script_for_srv = crate::routing::pac(script, &config.sys_proxy.routing);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { continue };
                    let script = script_for_srv.clone();
                    tokio::spawn(async move {
                        // 读掉请求行（只做最小解析，响应固定返回脚本）
                        let mut buf = [0u8; 2048];
                        let _ = stream.read(&mut buf).await;
                        let body = format!(
                            "HTTP/1.1 200 OK\r\n\
                             Content-Type: application/x-ns-proxy-autoconfig\r\n\
                             Content-Length: {}\r\n\
                             Connection: close\r\n\r\n{}",
                            script.len(),
                            script
                        );
                        let _ = stream.write_all(body.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    });
                }
            }
        }
    });

    *PAC_STATE.lock().map_err(|e| e.to_string())? = Some(PacState {
        port,
        shutdown: shutdown_tx,
    });
    Ok(())
}

/// 关闭 PAC 服务（幂等）。
pub fn stop() {
    if let Ok(mut guard) = PAC_STATE.lock() {
        *guard = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_mixed_port_placeholder() {
        assert_eq!(
            build_pac_script("PROXY 127.0.0.1:%mixed-port%;", 7890),
            "PROXY 127.0.0.1:7890;"
        );
        assert!(!build_pac_script(DEFAULT_PAC_SCRIPT, 7890).contains("%mixed-port%"));
        assert!(build_pac_script(DEFAULT_PAC_SCRIPT, 7890).contains("127.0.0.1:7890"));
    }
}

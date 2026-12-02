//! OAuth PKCE + 本地回环回调服务器，语义对照 `src/main/resolve/plugin/oauth.ts`。
//!
//! `generates` 纯函数（generate_pkce / generate_state）可单测；`browser_login` 起一个
//! 127.0.0.1 的临时 HTTP 服务器接收 `/callback`，用系统默认浏览器打开授权页（`shell.openExternal`）。

use sha2::{Digest, Sha256};
use tauri::Runtime;
use tauri_plugin_opener::OpenerExt;

use base64::Engine as _;

pub const CLIENT_ID: &str = "mihomo-party";
const CALLBACK_TIMEOUT_MS: u64 = 5 * 60 * 1000;

const B64URL: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
    &base64::alphabet::URL_SAFE,
    base64::engine::general_purpose::NO_PAD,
);

fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    getrandom::getrandom(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

#[derive(Debug, Clone)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
}

/// `generatePkce`：verifier = base64url(32 random bytes)，challenge = base64url(SHA256(verifier))。
pub fn generate_pkce() -> Result<PkcePair, String> {
    let verifier = B64URL.encode(random_bytes(32)?);
    let challenge = B64URL.encode(Sha256::digest(verifier.as_bytes()));
    Ok(PkcePair {
        verifier,
        challenge,
    })
}

/// `randomBytes(16).toString('base64url')`，用于 OAuth state。
pub fn generate_state() -> Result<String, String> {
    Ok(B64URL.encode(random_bytes(16)?))
}

#[derive(Debug, Clone)]
pub struct OAuthResult {
    pub code: String,
    pub verifier: String,
    pub redirect_uri: String,
}

/// 处理单个已接受的连接：读请求行 + 头，解析 `/callback` 的 query，返回 (code, state)。
async fn read_callback(stream: &mut tokio::net::TcpStream) -> Result<(String, String), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = tokio::io::AsyncReadExt::read(stream, &mut chunk)
            .await
            .map_err(|e| e.to_string())?;
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 64 * 1024 {
            return Err("callback request too large".to_string());
        }
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || n == 0 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let first_line = text.lines().next().unwrap_or("");
    // GET /callback?code=...&state=... HTTP/1.1
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut code = None;
    let mut state = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded = percent_decode(v);
            match k {
                "code" => code = Some(decoded),
                "state" => state = Some(decoded),
                _ => {}
            }
        }
    }
    Ok((code.unwrap_or_default(), state.unwrap_or_default()))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `browserLogin`：打开授权页并在本地回调服务器等待 code。失败文案与 TS 一致。
pub async fn browser_login<R: Runtime>(
    app: &tauri::AppHandle<R>,
    login_url: &str,
) -> Result<OAuthResult, String> {
    let pkce = generate_pkce()?;
    let state = generate_state()?;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    // 构造授权 URL
    let mut authorize = url::Url::parse(login_url).map_err(|_| "Invalid loginUrl".to_string())?;
    {
        let mut q = authorize.query_pairs_mut();
        q.append_pair("response_type", "code");
        q.append_pair("client_id", CLIENT_ID);
        q.append_pair("redirect_uri", &redirect_uri);
        q.append_pair("code_challenge", &pkce.challenge);
        q.append_pair("code_challenge_method", "S256");
        q.append_pair("state", &state);
        q.append_pair("scope", "subscribe");
    }

    // 打开浏览器；失败立即返回，不空等超时。
    let open_url = authorize.to_string();
    app.opener()
        .open_url(open_url, None::<&str>)
        .map_err(|e| e.to_string())?;

    let deadline =
        tokio::time::Instant::now() + std::time::Duration::from_millis(CALLBACK_TIMEOUT_MS);

    loop {
        // 等一个连接（带超时）
        let (mut stream, _addr) = match tokio::time::timeout_at(deadline, listener.accept()).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("Login timed out".to_string()),
        };

        let (req_code, req_state) = match read_callback(&mut stream).await {
            Ok((code, state)) => (code, state),
            Err(_) => continue,
        };

        let body = if req_code.is_empty() || req_state != state {
            "<html><body>Login failed. You may close this window.</body></html>"
        } else {
            "<html><body>Login complete. You may close this window.</body></html>"
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, resp.as_bytes()).await;

        if req_code.is_empty() || req_state != state {
            return Err("Invalid OAuth callback (state mismatch or missing code)".to_string());
        }
        return Ok(OAuthResult {
            code: req_code,
            verifier: pkce.verifier,
            redirect_uri,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_verifier_and_challenge() {
        let p = generate_pkce().unwrap();
        assert_eq!(p.verifier.len(), 43);
        assert!(
            p.verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        let expect = B64URL.encode(Sha256::digest(p.verifier.as_bytes()));
        assert_eq!(p.challenge, expect);
    }

    #[test]
    fn state_is_base64url() {
        let s = generate_state().unwrap();
        assert!(
            s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[test]
    fn percent_decode_decodes_query() {
        assert_eq!(percent_decode("abc%20def"), "abc def");
        assert_eq!(percent_decode("a+b"), "a b");
        assert_eq!(percent_decode("%E4%B8%AD"), "中");
    }
}

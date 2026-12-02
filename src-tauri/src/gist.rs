//! Gist 运行时配置同步，语义对照 `src/main/resolve/gistApi.ts`（L3 part B）。
//!
//! 把运行时配置（`factory::get_runtime_config_str`）上传为一个 Gist（可选 age 加密）。
//! `scheduleRuntimeConfigUpload`（300ms 防抖）与 `uploadRuntimeConfigIfChanged`（sha256
//! 去重）供内核启动 / mihomo / controled mihomo 变更后调用，取代 Node 的同名逻辑。

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::DialogExt;

const GIST_DESCRIPTION: &str = "Auto Synced Clash Party Runtime Config";
const GIST_FILENAME: &str = "clash-party.yaml";
const UPLOAD_DEBOUNCE_MS: u64 = 300;

/// 与 TS 一致：任何非 2xx 的 GitHub 响应都视为失败，避免 token 失效被当成成功。
async fn assert_github_ok(resp: reqwest::Response, action: &str) -> Result<Value, String> {
    let status = resp.status();
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("GitHub API {action}: invalid JSON body: {e}"))?;
    if !status.is_success() {
        let detail = match &body {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        return Err(format!(
            "GitHub API {action} failed with status {}: {}",
            status.as_u16(),
            detail
        ));
    }
    Ok(body)
}

fn hash_runtime_config(runtime_config: &str) -> String {
    let digest = Sha256::digest(runtime_config.as_bytes());
    hex(digest.as_slice())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// GitHub API 请求（带 http 代理到 mixed-port，与 TS chromeRequest proxy 一致）。
fn github_client(mixed_port: u16) -> Result<reqwest::Client, String> {
    let builder = reqwest::Client::builder();
    let builder = if mixed_port != 0 {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder.proxy(proxy)
    } else {
        builder.no_proxy()
    };
    builder
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("build http client: {e}"))
}

fn auth_headers(token: &str) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        "application/vnd.github+json".parse().unwrap(),
    );
    // token 由用户填写，可能含非法 header 字符；无法构造时不带认证头，由 GitHub 返回 401
    match reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")) {
        Ok(v) => {
            headers.insert(reqwest::header::AUTHORIZATION, v);
        }
        Err(_) => log::warn!("gist token contains invalid header characters"),
    }
    headers.insert(
        reqwest::header::HeaderName::from_static("x-github-api-version"),
        "2022-11-28".parse().unwrap(),
    );
    headers
}

/// `listGists`：列出当前 token 的 gists。
async fn list_gists(token: &str, mixed_port: u16) -> Result<Vec<Value>, String> {
    let client = github_client(mixed_port)?;
    let resp = client
        .get("https://api.github.com/gists")
        .headers(auth_headers(token))
        .send()
        .await
        .map_err(|e| format!("GitHub API list gists: {e}"))?;
    let body = assert_github_ok(resp, "list gists").await?;
    Ok(body.as_array().cloned().unwrap_or_default())
}

/// `createGist`。
async fn create_gist(token: &str, content: &str, mixed_port: u16) -> Result<(), String> {
    let client = github_client(mixed_port)?;
    let body = serde_json::json!({
        "description": GIST_DESCRIPTION,
        "public": false,
        "files": { GIST_FILENAME: { "content": content } }
    });
    let resp = client
        .post("https://api.github.com/gists")
        .headers(auth_headers(token))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("GitHub API create gist: {e}"))?;
    assert_github_ok(resp, "create gist").await?;
    Ok(())
}

/// `updateGist`。
async fn update_gist(token: &str, id: &str, content: &str, mixed_port: u16) -> Result<(), String> {
    let client = github_client(mixed_port)?;
    let body = serde_json::json!({
        "description": GIST_DESCRIPTION,
        "files": { GIST_FILENAME: { "content": content } }
    });
    let resp = client
        .patch(format!("https://api.github.com/gists/{id}"))
        .headers(auth_headers(token))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("GitHub API update gist: {e}"))?;
    assert_github_ok(resp, "update gist").await?;
    Ok(())
}

/// `uploadRuntimeConfigContent`：找到目标 gist（不存在则新建）并上传内容。
async fn upload_runtime_config_content(
    app: &AppHandle<impl Runtime>,
    runtime_config: &str,
) -> Result<bool, String> {
    let app_cfg = crate::config::app::get_app_config_impl(app, false).await?;
    let token = app_cfg
        .get("githubToken")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Ok(false);
    }
    let gist_age_encrypt = app_cfg
        .get("gistAgeEncrypt")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let gist_age_recipient = app_cfg
        .get("gistAgeRecipient")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mixed_port = crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .map(|c| {
            c.get("mixed-port")
                .and_then(|v| v.as_u64())
                .unwrap_or(crate::template::MIHOMO_MIXED_PORT) as u16
        })
        .unwrap_or(crate::template::MIHOMO_MIXED_PORT as u16);

    let gists = list_gists(&token, mixed_port).await?;
    let gist = gists
        .iter()
        .find(|g| g.get("description").and_then(|v| v.as_str()) == Some(GIST_DESCRIPTION))
        .cloned();

    let config = if gist_age_encrypt {
        crate::age::encrypt_age_content(runtime_config, &gist_age_recipient, "gist runtime config")?
    } else {
        runtime_config.to_string()
    };

    if let Some(gist) = gist {
        let id = gist
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Gist id missing".to_string())?;
        update_gist(&token, id, &config, mixed_port).await?;
    } else {
        create_gist(&token, &config, mixed_port).await?;
    }
    Ok(true)
}

/// 上传状态（对照 TS 的模块级 `lastUploadedRuntimeConfigHash` / `uploadingRuntimeConfigHash`）。
struct UploadState {
    last_uploaded: Option<String>,
    uploading: Option<String>,
}

static UPLOAD_STATE: Mutex<UploadState> = Mutex::new(UploadState {
    last_uploaded: None,
    uploading: None,
});

fn upload_state() -> std::sync::MutexGuard<'static, UploadState> {
    UPLOAD_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 上传后统一收尾：成功时记录哈希，并清掉进行中的标记（对照 TS 的 finally）。
fn finish_upload(runtime_config: &str, result: Result<bool, String>) -> Result<(), String> {
    let hash = hash_runtime_config(runtime_config);
    let mut s = upload_state();
    let res = match result {
        Ok(true) => {
            s.last_uploaded = Some(hash.clone());
            Ok(())
        }
        Ok(false) => Ok(()),
        Err(e) => Err(e),
    };
    if s.uploading.as_deref() == Some(hash.as_str()) {
        s.uploading = None;
    }
    res
}

/// `uploadRuntimeConfig`：无条件上传。
pub async fn upload_runtime_config<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let runtime_config = crate::factory::get_runtime_config_str();
    let hash = hash_runtime_config(&runtime_config);
    {
        let mut s = upload_state();
        s.uploading = Some(hash.clone());
    }
    let result = upload_runtime_config_content(app, &runtime_config).await;
    finish_upload(&runtime_config, result)
}

/// `uploadRuntimeConfigIfChanged`：哈希未变或正在上传时跳过。
pub async fn upload_runtime_config_if_changed<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<(), String> {
    let runtime_config = crate::factory::get_runtime_config_str();
    let hash = hash_runtime_config(&runtime_config);
    {
        let s = upload_state();
        if s.last_uploaded.as_deref() == Some(hash.as_str())
            || s.uploading.as_deref() == Some(hash.as_str())
        {
            return Ok(());
        }
    }
    {
        let mut s = upload_state();
        s.uploading = Some(hash.clone());
    }
    let result = upload_runtime_config_content(app, &runtime_config).await;
    finish_upload(&runtime_config, result)
}

/// 防抖定时器（对照 TS 的 `runtimeConfigUploadTimer` / `runtimeConfigUploadQueue`）。
static DEBOUNCE_TIMEOUT: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);
static DEBOUNCE_QUEUE: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

/// `scheduleRuntimeConfigUpload`：防抖 300ms 后排队上传。
pub fn schedule_runtime_config_upload() {
    let app = match crate::events::latest_app_handle() {
        Some(a) => a,
        None => return,
    };

    // 取消旧定时器
    if let Some(handle) = DEBOUNCE_TIMEOUT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        handle.abort();
    }

    let handle = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(UPLOAD_DEBOUNCE_MS)).await;

        // 串行化上传队列（对照 TS 的 runtimeConfigUploadQueue）
        let previous = DEBOUNCE_QUEUE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let queued = async move {
            if let Some(prev) = previous {
                let _ = prev.await;
            }
            if let Err(e) = upload_runtime_config_if_changed(&app).await {
                log::warn!("[GistApi] Failed to sync runtime config to Gist: {e}");
            }
        };
        let handle = tauri::async_runtime::spawn(queued);
        *DEBOUNCE_QUEUE.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    });

    *DEBOUNCE_TIMEOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
}

/// `getGistUrl` channel 内部实现：返回既有 gist 的 html_url；不存在则上传后取。
pub async fn get_gist_url<R: Runtime>(app: &AppHandle<R>) -> Result<String, String> {
    let app_cfg = crate::config::app::get_app_config_impl(app, false).await?;
    let token = app_cfg
        .get("githubToken")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Ok(String::new());
    }

    let mixed_port = crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .map(|c| {
            c.get("mixed-port")
                .and_then(|v| v.as_u64())
                .unwrap_or(crate::template::MIHOMO_MIXED_PORT) as u16
        })
        .unwrap_or(crate::template::MIHOMO_MIXED_PORT as u16);

    let gists = list_gists(&token, mixed_port).await?;
    let gist = gists
        .iter()
        .find(|g| g.get("description").and_then(|v| v.as_str()) == Some(GIST_DESCRIPTION))
        .cloned();
    if let Some(gist) = gist {
        return Ok(gist
            .get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string());
    }

    // 不存在则先上传再查
    upload_runtime_config(app).await?;
    let gists = list_gists(&token, mixed_port).await?;
    let gist = gists
        .iter()
        .find(|g| g.get("description").and_then(|v| v.as_str()) == Some(GIST_DESCRIPTION))
        .cloned();
    gist.map(|g| {
        g.get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    })
    .ok_or_else(|| "Gist not found".to_string())
}

/// `generateGistAgeKeyPair`：与 TS `generateAgeKeyPair` 一致（X25519 identity）。
///
/// TS 的 `generateIdentity()` 生成 X25519（`AGE-SECRET-KEY-1`），必须沿用 X25519 而非 PQ，
/// 才能被 `parseAgeSecretKeys`/`parseAgeRecipients` 识别。
#[allow(deprecated)]
pub fn generate_gist_age_key_pair() -> Result<Value, String> {
    use age::secrecy::ExposeSecret;
    let identity = age::x25519::Identity::generate();
    let secret_key = identity.to_string().expose_secret().to_string();
    let recipient = identity.to_public().to_string();
    Ok(serde_json::json!({
        "secretKey": secret_key,
        "recipient": recipient,
    }))
}

/// 写文件后把权限调整为 0600（对照 TS 的 `{ mode: 0o600 }`）。
#[cfg(unix)]
fn write_mode_0600(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn write_mode_0600(_path: &std::path::Path) {}

/// `exportGistAgeSecretKey` channel 内部实现。
pub async fn export_gist_age_secret_key<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let app_cfg = crate::config::app::get_app_config_impl(app, false).await?;
    let secret_key = app_cfg
        .get("gistAgeSecretKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if secret_key.is_empty() {
        return Err("Gist Age private key has not been generated".to_string());
    }

    let dialog = app
        .dialog()
        .file()
        .set_title("Export Gist Age Private Key")
        .set_file_name("clash-party-gist-age-secret-key.txt")
        .add_filter("Text File", &["txt"])
        .add_filter("All Files", &["*"]);
    let Some(path) = dialog.blocking_save_file() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;

    let content = format!("{}\n", secret_key.trim());
    crate::fsutil::atomic_write(&path, content.as_bytes())?;
    write_mode_0600(&path);
    Ok(true)
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_gist_url_cmd<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    get_gist_url(&app).await
}

#[tauri::command]
pub async fn generate_gist_age_key_pair_cmd() -> Result<Value, String> {
    generate_gist_age_key_pair()
}

#[tauri::command]
pub async fn export_gist_age_secret_key_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    export_gist_age_secret_key(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_config_like_sha256_hex() {
        // sha256("abc")
        assert_eq!(
            hash_runtime_config("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_runtime_config(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn generates_x25519_key_pair() {
        let pair = generate_gist_age_key_pair().unwrap();
        let secret = pair["secretKey"].as_str().unwrap();
        let recipient = pair["recipient"].as_str().unwrap();
        assert!(secret.starts_with("AGE-SECRET-KEY-1"), "{secret}");
        assert!(recipient.starts_with("age1"), "{recipient}");
        // TS parseAgeRecipients 能识别
        assert_eq!(
            crate::age::parse_age_recipients(recipient),
            vec![recipient.to_string()]
        );
    }
}

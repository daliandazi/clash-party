//! 应用更新（L3 part D）：checkUpdate / downloadAndInstallUpdate。
//!
//! 对照 `src/main/resolve/autoUpdater.ts`：检查 `latest.yml`，下载安装包并校验
//! sha256，按平台启动安装器。下载进度通过 `updateDownloadProgress` 事件推给前端。

use std::path::Path;
#[cfg(target_os = "windows")]
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Runtime};

const GITHUB_PROXIES: [&str; 4] = [
    "https://gh-proxy.org",
    "https://ghfast.top",
    "https://down.clashparty.org",
    "https://download.mihomo.party",
];
const DEFAULT_MIXED_PORT: u16 = 7890;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersion {
    pub version: String,
    pub changelog: String,
}

// `downloadAndInstallUpdate` 复用同一个安装 promise（与 TS 的 updateInstallPromise 一致）。
static INSTALL_LOCK: Mutex<Option<bool>> = Mutex::new(None);

fn build_download_urls(github_url: &str, proxy_pref: &str) -> Vec<String> {
    if proxy_pref == "direct" {
        return vec![github_url.to_string()];
    }
    if !proxy_pref.is_empty() && proxy_pref != "auto" {
        return vec![format!("{proxy_pref}/{github_url}")];
    }
    let mut urls: Vec<String> = GITHUB_PROXIES
        .iter()
        .map(|p| format!("{p}/{github_url}"))
        .collect();
    urls.push(github_url.to_string());
    urls
}

/// 混合端口为 0 表示代理关闭，此时必须直连。
fn updater_proxy(mixed_port: u16) -> bool {
    mixed_port != 0
}

fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// 是否便携版（exe 同目录存在 `PORTABLE` 文件）。
fn is_portable() -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    dir.join("PORTABLE").exists()
}

#[cfg(target_os = "windows")]
fn exe_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
}

#[cfg(target_os = "windows")]
fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn resources_files_dir() -> PathBuf {
    crate::paths::resources_files_dir()
}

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

async fn github_proxy<R: Runtime>(app: &AppHandle<R>) -> String {
    crate::config::app::get_app_config_value(app, false)
        .await
        .map(|c| {
            c.get("githubProxy")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default()
}

/// `compareVersions`：1=新 -1=旧 0=相同。
fn compare_versions(a: &str, b: &str) -> i32 {
    let parse_part = |part: &str| -> i32 {
        let num_part = part.split('-').next().unwrap_or("");
        num_part.parse::<i32>().unwrap_or(0)
    };
    let v1: Vec<i32> = a
        .trim_start_matches('v')
        .split('.')
        .map(parse_part)
        .collect();
    let v2: Vec<i32> = b
        .trim_start_matches('v')
        .split('.')
        .map(parse_part)
        .collect();
    let len = v1.len().max(v2.len());
    for i in 0..len {
        let n1 = v1.get(i).copied().unwrap_or(0);
        let n2 = v2.get(i).copied().unwrap_or(0);
        if n1 > n2 {
            return 1;
        }
        if n1 < n2 {
            return -1;
        }
    }
    0
}

/// 下载 URL 列表（带代理回退），返回字节；非 2xx 视为失败并尝试下一个源。
async fn try_download(
    urls: &[String],
    use_proxy: bool,
    mixed_port: u16,
    timeout: u64,
    on_progress: Option<&(dyn Fn(u64, u64) + Sync)>,
) -> Result<Vec<u8>, String> {
    let mut last_error: Option<String> = None;
    for url in urls {
        let builder = reqwest::Client::builder();
        let builder = if use_proxy && mixed_port != 0 {
            let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
                .map_err(|e| format!("build proxy: {e}"))?;
            builder.proxy(proxy)
        } else {
            builder.no_proxy()
        };
        let builder = if timeout == 0 {
            builder
        } else {
            builder.timeout(std::time::Duration::from_secs(timeout))
        };
        let client = match builder.build() {
            Ok(c) => c,
            Err(e) => {
                last_error = Some(format!("build http client: {e}"));
                continue;
            }
        };
        let resp = client
            .get(url)
            .header("Content-Type", "application/octet-stream")
            .send()
            .await;
        let mut resp = match resp {
            Ok(r) => r,
            Err(e) => {
                last_error = Some(e.to_string());
                continue;
            }
        };
        let status = resp.status();
        if !status.is_success() {
            last_error = Some(format!("Request failed with status {status}: {url}"));
            continue;
        }

        // 读 body，带进度回调
        let total = resp.content_length().unwrap_or(0);
        let mut buf = Vec::new();
        while let Ok(n) = resp.chunk().await {
            let Some(chunk) = n else { break };
            buf.extend_from_slice(&chunk);
            if let Some(cb) = on_progress {
                cb(buf.len() as u64, total);
            }
        }
        return Ok(buf);
    }
    Err(last_error.unwrap_or_else(|| "all download sources failed".to_string()))
}

/// 从 GitHub API 拿 asset 的 sha256 digest；失败回退到 `.sha256` 校验文件。
async fn resolve_expected_sha256(
    _app: &AppHandle<impl Runtime>,
    version: &str,
    file: &str,
    use_proxy: bool,
    mixed_port: u16,
    github_base: &str,
    proxy_pref: &str,
) -> Result<String, String> {
    match get_release_sha256_from_api(version, file, use_proxy, mixed_port).await {
        Ok(hash) => Ok(hash),
        Err(api_err) => {
            log::warn!(
                "Failed to get update SHA-256 from GitHub API, falling back to release checksum file: {api_err}"
            );
            let sha_urls = build_download_urls(&format!("{github_base}{file}.sha256"), proxy_pref);
            let bytes = try_download(&sha_urls, use_proxy, mixed_port, 15, None).await?;
            let text = String::from_utf8_lossy(&bytes);
            let hash = text.split_whitespace().next().unwrap_or("").trim();
            if hash.is_empty() {
                return Err("empty sha256 checksum file".to_string());
            }
            Ok(hash.to_lowercase())
        }
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

async fn get_release_sha256_from_api(
    version: &str,
    file: &str,
    use_proxy: bool,
    mixed_port: u16,
) -> Result<String, String> {
    let tag = url_encode(&format!("v{version}"));
    let url =
        format!("https://api.github.com/repos/mihomo-party-org/mihomo-party/releases/tags/{tag}");
    let builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(5));
    let builder = if use_proxy && mixed_port != 0 {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder.proxy(proxy)
    } else {
        builder.no_proxy()
    };
    let client = builder
        .build()
        .map_err(|e| format!("build http client: {e}"))?;
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("GitHub API error: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("GitHub API error: {e}"))?;
    if !status.is_success() {
        return Err(format!("GitHub API HTTP {status}"));
    }
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("GitHub API parse: {e}"))?;
    let digest = value
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|assets| {
            assets
                .iter()
                .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(file))
        })
        .and_then(|a| a.get("digest").and_then(|d| d.as_str()));
    let Some(digest) = digest else {
        return Err(format!(
            "GitHub Release does not provide a SHA-256 digest for \"{file}\""
        ));
    };
    let rest = digest
        .strip_prefix("sha256:")
        .unwrap_or(digest)
        .to_ascii_lowercase();
    if rest.len() == 64 && rest.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(rest)
    } else {
        Err(format!(
            "GitHub Release does not provide a SHA-256 digest for \"{file}\""
        ))
    }
}

/// `checkUpdate`：读 latest.yml 并比较版本。
pub async fn check_update<R: Runtime>(app: &AppHandle<R>) -> Result<Option<AppVersion>, String> {
    let (mixed, proxy_pref) = tokio::join!(mixed_port(app), github_proxy(app));
    let github_url =
        "https://github.com/mihomo-party-org/mihomo-party/releases/latest/download/latest.yml";
    let urls = build_download_urls(github_url, &proxy_pref);
    let bytes = try_download(&urls, updater_proxy(mixed), mixed, 15, None).await?;
    let text = String::from_utf8_lossy(&bytes);
    let parsed = crate::yaml::parse(&text);
    let version = parsed.get("version").and_then(|v| v.as_str());
    let Some(version) = version else {
        return Err("Invalid latest.yml from update source".to_string());
    };
    if version.is_empty() {
        return Err("Invalid latest.yml from update source".to_string());
    }
    let changelog = parsed
        .get("changelog")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if compare_versions(version, &current_version()) > 0 {
        Ok(Some(AppVersion {
            version: version.to_string(),
            changelog,
        }))
    } else {
        Ok(None)
    }
}

/// `downloadAndInstallUpdate(version)`。
pub fn download_and_install_update<R: Runtime>(
    app: &AppHandle<R>,
    version: String,
) -> impl std::future::Future<Output = Result<(), String>> + Send {
    let app = app.clone();
    async move { install_update(&app, &version).await }
}

async fn install_update<R: Runtime>(app: &AppHandle<R>, version: &str) -> Result<(), String> {
    // 全局单飞：同一时刻只允许一次安装
    {
        let mut guard = INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if *guard == Some(true) {
            return Ok(());
        }
        *guard = Some(true);
    }
    let result = install_update_inner(app, version).await;
    {
        let mut guard = INSTALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }
    result
}

async fn install_update_inner<R: Runtime>(app: &AppHandle<R>, version: &str) -> Result<(), String> {
    let (mixed, proxy_pref) = tokio::join!(mixed_port(app), github_proxy(app));
    let github_base =
        format!("https://github.com/mihomo-party-org/mihomo-party/releases/download/v{version}/");

    let platform = crate::template::current_platform();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86_64") {
        "x64"
    } else {
        "ia32"
    };
    let key = format!("{platform}-{arch}");
    let mut file = match key.as_str() {
        "win32-x64" => format!("clash-party-windows-{version}-x64-setup.exe"),
        "win32-ia32" => format!("clash-party-windows-{version}-ia32-setup.exe"),
        "win32-arm64" => format!("clash-party-windows-{version}-arm64-setup.exe"),
        "darwin-x64" => format!("clash-party-macos-{version}-x64.pkg"),
        "darwin-arm64" => format!("clash-party-macos-{version}-arm64.pkg"),
        _ => {
            return Err(crate::i18n::t(
                &crate::config::app::get_app_config_value(app, false)
                    .await
                    .map(|c| {
                        c.get("language")
                            .and_then(|v| v.as_str())
                            .unwrap_or("zh-CN")
                            .to_string()
                    })
                    .unwrap_or_else(|_| "zh-CN".to_string()),
                "common.error.autoUpdateNotSupported",
            ));
        }
    };

    if is_portable() {
        file = file.replace("-setup.exe", "-portable.7z");
    }
    if platform == "win32" && cfg!(target_os = "windows") {
        // Windows 10 以下用 win7 安装包
        #[cfg(target_os = "windows")]
        {
            use std::process::Command;
            let release = Command::new("cmd")
                .args(["/C", "ver"])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| {
                    s.split_whitespace()
                        .find(|t| t.contains('.'))
                        .and_then(|t| {
                            t.split('.')
                                .nth(2)
                                .and_then(|n| n.trim().parse::<u32>().ok())
                        })
                });
            if let Some(build) = release
                && build < 10240
            {
                file = file.replace("windows", "win7");
            }
        }
    }
    if platform == "darwin" {
        file = macos_version_adjust(file);
    }

    let data_dir = crate::paths::data_dir(app)?;
    let target = data_dir.join(&file);
    let use_proxy = updater_proxy(mixed);

    if !target.exists() {
        let expected = resolve_expected_sha256(
            app,
            version,
            &file,
            use_proxy,
            mixed,
            &github_base,
            &proxy_pref,
        )
        .await?;

        // 进度只允许单调递增，避免多代理重试导致回退
        let progress_ctx = std::sync::Arc::new(Mutex::new(-1i32));
        let app_for_progress = app.clone();
        let ctx_for_cb = progress_ctx.clone();
        let on_progress = move |loaded: u64, total: u64| {
            let percent = if total == 0 {
                0
            } else {
                ((loaded as f64 / total as f64) * 100.0).round() as i32
            };
            let mut last = ctx_for_cb.lock().unwrap_or_else(|e| e.into_inner());
            if percent <= *last {
                return;
            }
            *last = percent;
            let _ = app_for_progress.emit(
                "updateDownloadProgress",
                serde_json::json!({ "status": "downloading", "percent": percent }),
            );
        };
        let dl_urls = build_download_urls(&format!("{github_base}{file}"), &proxy_pref);
        let bytes = try_download(&dl_urls, use_proxy, mixed, 0, Some(&on_progress)).await?;

        let _ = app.emit(
            "updateDownloadProgress",
            serde_json::json!({ "status": "verifying" }),
        );

        let actual = sha256_hex(&bytes);
        if actual != expected.to_ascii_lowercase() {
            return Err(format!(
                "File integrity check failed: expected {expected}, got {actual}"
            ));
        }
        std::fs::write(&target, &bytes).map_err(|e| format!("write {}: {e}", target.display()))?;
    }

    launcher(app, &file, &target).await
}

#[cfg(target_os = "macos")]
fn macos_version_adjust(file: String) -> String {
    use std::process::Command;
    let product = Command::new("sw_vers")
        .args(["-productVersion"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let major = product
        .trim()
        .split('.')
        .next()
        .and_then(|n| n.parse::<u32>().ok());
    if let Some(m) = major
        && m < 11
    {
        file.replace("macos", "catalina")
    } else {
        file
    }
}

#[cfg(not(target_os = "macos"))]
fn macos_version_adjust(file: String) -> String {
    file
}

/// 按平台启动安装器。
async fn launcher<R: Runtime>(app: &AppHandle<R>, file: &str, target: &Path) -> Result<(), String> {
    if file.ends_with(".exe") {
        #[cfg(target_os = "windows")]
        {
            launch_windows_installer(app, target).await?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (app, target);
        }
    }
    if file.ends_with(".7z") {
        #[cfg(target_os = "windows")]
        {
            extract_7z(app, target).await?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (app, target);
        }
    }
    if file.ends_with(".pkg") {
        #[cfg(target_os = "macos")]
        {
            launch_macos_pkg(app, target).await?;
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (app, target);
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
async fn launch_windows_installer<R: Runtime>(
    app: &AppHandle<R>,
    installer: &Path,
) -> Result<(), String> {
    use tokio::process::Command;
    let installer_path = installer.to_string_lossy().to_string();
    let args = ["/S", "--updated", "--force-run"];
    let is_admin = crate::admin::check_admin_privileges().await?;
    if is_admin {
        let _ = Command::new(&installer_path).args(args).spawn();
    } else {
        let escaped_path = installer_path.replace('\'', "''");
        let args_string = args
            .iter()
            .map(|a| a.replace('\'', "''"))
            .collect::<Vec<_>>()
            .join("', '");
        let command = format!(
            "powershell -NoProfile -Command \"Start-Process -FilePath '{escaped_path}' -ArgumentList '{args_string}' -Verb RunAs -WindowStyle Hidden\""
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &command])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }
    app.exit(0);
    Ok(())
}

#[cfg(target_os = "windows")]
async fn extract_7z<R: Runtime>(app: &AppHandle<R>, archive: &Path) -> Result<(), String> {
    use tokio::process::Command;
    let data_dir = crate::paths::data_dir(app)?;
    let seven_zip = data_dir.join("7za.exe");
    std::fs::copy(resources_files_dir().join("7za.exe"), &seven_zip)
        .map_err(|e| format!("copy 7za.exe: {e}"))?;
    let cmd = format!(
        "timeout /t 2 /nobreak >nul && \"{}\" x -o\"{}\" -y \"{}\" & start \"\" \"{}\"",
        seven_zip.display(),
        exe_dir().display(),
        archive.display(),
        exe_path().display()
    );
    let _ = Command::new("cmd").args(["/C", &cmd]).spawn();
    app.exit(0);
    Ok(())
}

#[cfg(target_os = "macos")]
async fn launch_macos_pkg<R: Runtime>(app: &AppHandle<R>, pkg: &Path) -> Result<(), String> {
    use tokio::process::Command;
    let pkg_str = pkg.to_string_lossy().replace(' ', "\\ ");
    let shell_cmd = format!("installer -pkg {} -target /", pkg_str);
    let command = format!("do shell script \"{shell_cmd}\" with administrator privileges");
    let out = Command::new("osascript")
        .args(["-e", &command])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        app.request_restart();
        app.exit(0);
        return Ok(());
    }
    // fallback：用 opener 打开 pkg
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(pkg.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn check_update_cmd<R: Runtime>(app: AppHandle<R>) -> Result<Option<AppVersion>, String> {
    check_update(&app).await
}

#[tauri::command]
pub async fn download_and_install_update_cmd<R: Runtime>(
    app: AppHandle<R>,
    version: String,
) -> Result<(), String> {
    download_and_install_update(&app, version).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_versions_lexicographic_numeric() {
        assert_eq!(compare_versions("1.0.0", "1.0.0"), 0);
        assert_eq!(compare_versions("1.0.1", "1.0.0"), 1);
        assert_eq!(compare_versions("1.0.0", "1.0.1"), -1);
        assert_eq!(compare_versions("1.10.0", "1.2.0"), 1);
        assert_eq!(compare_versions("v2.0.0", "1.9.0"), 1);
        assert_eq!(compare_versions("1.0.0-beta", "1.0.0"), 0);
        // 缺段按 0 处理
        assert_eq!(compare_versions("2", "1.9.9"), 1);
        assert_eq!(compare_versions("1", "1.0.0"), 0);
    }

    #[test]
    fn download_urls_respect_proxy_pref() {
        let url = "https://github.com/x/y";
        assert_eq!(build_download_urls(url, "direct"), vec![url]);
        assert_eq!(
            build_download_urls(url, "https://p.example"),
            vec!["https://p.example/https://github.com/x/y"]
        );
        let auto = build_download_urls(url, "auto");
        assert_eq!(auto.len(), 5);
        assert_eq!(auto[4], url);
    }

    #[test]
    fn sha256_is_lowercase_hex() {
        let h = sha256_hex(b"hello");
        assert_eq!(h.len(), 64);
        assert!(
            h.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(
            h,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("v1.0.0"), "v1.0.0");
        assert_eq!(url_encode("a b"), "a%20b");
    }
}

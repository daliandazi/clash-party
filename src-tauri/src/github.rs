//! mihomo 内核的 GitHub 标签列表与版本安装（L3 part D）。
//!
//! 对照 `src/main/utils/github.ts`：标签列表带 5 分钟缓存；安装特定版本时先停内核，
//! 下载 zip（Windows）/ gz（其余平台）并解压到内核目录，gz 走临时文件 + 原子替换。

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};

use crate::paths;

const GITHUB_PROXIES: [&str; 4] = [
    "https://gh-proxy.org",
    "https://ghfast.top",
    "https://down.clashparty.org",
    "https://download.mihomo.party",
];
const CACHE_EXPIRY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const API_BASE: &str = "https://api.github.com";
const API_VERSION: &str = "2022-11-28";
const TAGS_PER_PAGE: u32 = 100;

const PLATFORM_MAP: [(&str, &str); 6] = [
    ("win32-x64", "mihomo-windows-amd64-compatible"),
    ("win32-ia32", "mihomo-windows-386"),
    ("win32-arm64", "mihomo-windows-arm64"),
    ("darwin-x64", "mihomo-darwin-amd64-compatible"),
    ("darwin-arm64", "mihomo-darwin-arm64"),
    ("linux-x64", "mihomo-linux-amd64-compatible"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GithubTag {
    pub name: String,
    pub zipball_url: String,
    pub tarball_url: String,
}

/// `process.platform`（darwin/win32/linux）与 `process.arch`。
fn platform() -> &'static str {
    crate::template::current_platform()
}

fn arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "ia32"
    } else {
        "x64"
    }
}

/// 下载 URL 的代理前缀列表（与 `buildDownloadUrls` 一致）。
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

// ---------------------------------------------------------------------------
// 标签缓存
// ---------------------------------------------------------------------------

struct VersionCache {
    data: Vec<GithubTag>,
    timestamp: std::time::Instant,
}

static VERSION_CACHE: Mutex<Option<HashMap<String, VersionCache>>> = Mutex::new(None);

fn cache_key(owner: &str, repo: &str) -> String {
    format!("{owner}/{repo}")
}

/// `getGitHubTags`：带缓存地拉取标签列表。
pub async fn get_github_tags(force_refresh: bool) -> Result<Vec<GithubTag>, String> {
    let key = cache_key("MetaCubeX", "mihomo");
    if !force_refresh
        && let Ok(guard) = VERSION_CACHE.lock()
        && let Some(map) = guard.as_ref()
        && let Some(cache) = map.get(&key)
        && cache.timestamp.elapsed() < CACHE_EXPIRY
    {
        return Ok(cache.data.clone());
    }

    let url = format!("{API_BASE}/repos/MetaCubeX/mihomo/tags?per_page={TAGS_PER_PAGE}");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .no_proxy()
        .build()
        .map_err(|e| format!("build http client: {e}"))?;
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", API_VERSION)
        .send()
        .await
        .map_err(|e| format!("GitHub API error: {e}"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("GitHub API error: {e}"))?;
    if !status.is_success() {
        return Err(format!("GitHub API error: HTTP {status}"));
    }

    let data: Vec<GithubTag> =
        serde_json::from_str(&body).map_err(|e| format!("Failed to fetch version list: {e}"))?;

    if let Ok(mut guard) = VERSION_CACHE.lock() {
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(
            key,
            VersionCache {
                data: data.clone(),
                timestamp: std::time::Instant::now(),
            },
        );
    }
    Ok(data)
}

/// `clearVersionCache`。
pub fn clear_version_cache() {
    let key = cache_key("MetaCubeX", "mihomo");
    if let Ok(mut guard) = VERSION_CACHE.lock()
        && let Some(map) = guard.as_mut()
    {
        map.remove(&key);
    }
}

/// 下载一个 URL（带代理回退），返回字节；非 2xx 视为失败并尝试下一个源。
async fn try_download(urls: &[String], timeout: u64) -> Result<Vec<u8>, String> {
    let mut last_error: Option<String> = None;
    for url in urls {
        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout))
            .no_proxy()
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                last_error = Some(format!("build http client: {e}"));
                continue;
            }
        };
        match client.get(url).send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    last_error = Some(format!("HTTP {status}"));
                    continue;
                }
                match resp.bytes().await {
                    Ok(b) => return Ok(b.to_vec()),
                    Err(e) => last_error = Some(e.to_string()),
                }
            }
            Err(e) => last_error = Some(e.to_string()),
        }
    }
    Err(format!(
        "Download error: {}",
        last_error.unwrap_or_else(|| "all sources failed".to_string())
    ))
}

/// 清理临时文件（失败仅告警）。
fn cleanup_temp_file(path: &Path) {
    if path.exists()
        && let Err(e) = std::fs::remove_file(path)
    {
        log::warn!("Failed to remove temporary file {}: {e}", path.display());
    }
}

/// `installMihomoCore(version)`。
pub async fn install_mihomo_core(version: &str) -> Result<(), String> {
    install_mihomo_core_impl(version).await.map_err(|e| {
        // 解压失败时下载的压缩包会一直留在内核目录里，每次重试再落一份
        cleanup_temp_file(&paths::core_dir().join("temp-core.zip"));
        cleanup_temp_file(&paths::core_dir().join("temp-core.gz"));
        format!("Failed to install core: {e}")
    })
}

async fn install_mihomo_core_impl(version: &str) -> Result<(), String> {
    let key = format!("{}-{}", platform(), arch());
    let name = PLATFORM_MAP
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .ok_or_else(|| format!("Unsupported platform \"{key}\""))?;

    let is_win = platform() == "win32";
    let url_ext = if is_win { "zip" } else { "gz" };
    let download_url = format!(
        "https://github.com/MetaCubeX/mihomo/releases/download/{version}/{name}-{version}.{url_ext}"
    );

    let core_dir = paths::core_dir();
    let temp = core_dir.join(format!("temp-core.{url_ext}"));
    let exe_file = format!("{name}{}", if is_win { ".exe" } else { "" });
    let target_file = format!("mihomo-specific{}", if is_win { ".exe" } else { "" });
    let target = core_dir.join(&target_file);

    // 目标文件已存在时先停内核
    if target.exists() {
        let app = crate::events::latest_app_handle();
        if let Some(app) = app {
            crate::core_manager::stop_core(app, true).await?;
        }
    }

    // 下载
    let urls = build_download_urls(&download_url, "");
    let bytes = try_download(&urls, 30).await?;
    if let Err(e) = std::fs::write(&temp, &bytes) {
        cleanup_temp_file(&temp);
        return Err(format!("write download to {} failed: {e}", temp.display()));
    }

    let result = extract_core(&temp, &core_dir, &exe_file, &target_file, &target, is_win);

    cleanup_temp_file(&temp);
    result
}

/// 解压 zip/gz 到内核目录。
fn extract_core(
    archive: &Path,
    core_dir: &Path,
    exe_file: &str,
    target_file: &str,
    target: &Path,
    is_win: bool,
) -> Result<(), String> {
    if is_win {
        // zip：找包含 exe 文件名的 entry，覆盖写到 targetFile
        let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("open zip failed: {e}"))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let entry_name = entry.name().to_string();
            if entry_name.contains(exe_file) {
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                let parent = target.parent().unwrap_or(core_dir);
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                crate::fsutil::atomic_write(target, &buf)?;
                return Ok(());
            }
        }
        return Err(format!("Executable file not found in zip: {exe_file}"));
    }

    // gz：解压到临时文件再原子替换
    let staging = core_dir.join(format!("{target_file}.download"));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let decoder = flate2::read::GzDecoder::new(file);
        let mut reader = std::io::BufReader::new(decoder);
        let mut out = std::fs::File::create(&staging).map_err(|e| e.to_string())?;
        std::io::copy(&mut reader, &mut out).map_err(|e| e.to_string())?;
        // macOS 数据目录带空格，无法拼 shell chmod；直接用 chmod 位
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        std::fs::rename(&staging, target).map_err(|e| e.to_string())?;
        Ok(())
    })();

    if result.is_err() {
        cleanup_temp_file(&staging);
    }
    result
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn fetch_mihomo_tags_cmd<R: Runtime>(
    app: AppHandle<R>,
    force_refresh: Option<bool>,
) -> Result<Vec<GithubTag>, String> {
    let _ = app;
    get_github_tags(force_refresh.unwrap_or(false)).await
}

#[tauri::command]
pub async fn install_specific_mihomo_core_cmd<R: Runtime>(
    app: AppHandle<R>,
    version: String,
) -> Result<(), String> {
    let _ = app;
    clear_version_cache();
    install_mihomo_core(&version).await
}

#[tauri::command]
pub async fn clear_mihomo_version_cache_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let _ = app;
    clear_version_cache();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_arch() {
        let a = arch();
        assert!(matches!(a, "x64" | "arm64" | "ia32"));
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
        assert_eq!(
            build_download_urls(url, ""),
            build_download_urls(url, "auto")
        );
    }

    #[test]
    fn cache_key_joins_owner_repo() {
        assert_eq!(cache_key("MetaCubeX", "mihomo"), "MetaCubeX/mihomo");
    }
}

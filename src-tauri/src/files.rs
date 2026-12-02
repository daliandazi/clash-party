//! 阶段 2：无副作用的文件读写命令，行为对照 `src/main` 的 Node 实现。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::Deserialize;
use serde::Serialize;
use tauri::{AppHandle, Runtime};

use crate::{fsutil, paths};

const DEFAULT_PROFILE: &str = "proxies: []\nproxy-groups: []\nrules: []\n";

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AppConfig {
    diff_work_dir: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProfileConfig {
    current: Option<String>,
}

/// 与 Node `config/profile.ts` 的 `isAbsolutePath` 一致。
fn is_absolute_path(path: &str) -> bool {
    path.starts_with('/') || regex_win_drive(path)
}

fn regex_win_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

fn read_diff_work_dir(config_path: &Path) -> bool {
    std::fs::read_to_string(config_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<AppConfig>(&s).ok())
        .and_then(|c| c.diff_work_dir)
        .unwrap_or(false)
}

fn read_current_profile(profile_config_path: &Path) -> Option<String> {
    std::fs::read_to_string(profile_config_path)
        .ok()
        .and_then(|s| serde_yaml_ng::from_str::<ProfileConfig>(&s).ok())
        .and_then(|c| c.current)
}

/// 绝对路径直接使用，否则相对工作目录（`work` 或 `work/{current or 'default'}`）。
fn resolve_file_path(
    data_dir: &Path,
    path: &str,
    diff_work_dir: bool,
    current: Option<&str>,
) -> PathBuf {
    if is_absolute_path(path) {
        PathBuf::from(path)
    } else {
        paths::work_dir(data_dir, diff_work_dir, current).join(path)
    }
}

/// 与 Node `sys/misc.ts` 的 `readImageFileDataURL` 一致（.ico/.icns 不再走 nativeImage）。
fn image_mime(ext: &str) -> &'static str {
    match ext {
        ".jpg" | ".jpeg" => "image/jpeg",
        ".webp" => "image/webp",
        ".gif" => "image/gif",
        ".ico" => "image/x-icon",
        ".icns" => "image/icns",
        _ => "image/png",
    }
}

async fn read_str_if_exists(path: &Path) -> Result<String, String> {
    if !path.exists() {
        return Ok(String::new());
    }
    tokio::fs::read_to_string(path)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[tauri::command]
pub async fn get_rule_str<R: Runtime>(app: AppHandle<R>, id: String) -> Result<String, String> {
    let dir = paths::data_dir(&app)?;
    let path = paths::rule_path(&dir, &id)?;
    tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[tauri::command]
pub async fn set_rule_str<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    str: String,
) -> Result<(), String> {
    let dir = paths::data_dir(&app)?;
    let path = paths::rule_path(&dir, &id)?;
    fsutil::atomic_write_async(path, str.into_bytes()).await
}

#[tauri::command]
pub async fn get_override<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    ext: String,
) -> Result<String, String> {
    let dir = paths::data_dir(&app)?;
    let path = paths::override_path(&dir, &id, &ext)?;
    read_str_if_exists(&path).await
}

#[tauri::command]
pub async fn set_override<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    ext: String,
    str: String,
) -> Result<(), String> {
    if !matches!(ext.as_str(), "js" | "yaml") {
        return Err(format!("only js/yaml can be written, got: {ext:?}"));
    }
    let dir = paths::data_dir(&app)?;
    let path = paths::override_path(&dir, &id, &ext)?;
    fsutil::atomic_write_async(path, str.into_bytes()).await
}

#[tauri::command]
pub async fn get_profile_str<R: Runtime>(
    app: AppHandle<R>,
    id: Option<String>,
) -> Result<String, String> {
    let dir = paths::data_dir(&app)?;
    // 与 Node `id || 'default'` 一致：空字符串也回退到 default
    let id = id.filter(|s| !s.is_empty());
    let path = paths::profile_path(&dir, id.as_deref().unwrap_or("default"))?;
    if path.exists() {
        tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| format!("{}: {e}", path.display()))
    } else {
        Ok(DEFAULT_PROFILE.to_string())
    }
}

#[tauri::command]
pub async fn read_theme<R: Runtime>(app: AppHandle<R>, theme: String) -> Result<String, String> {
    let dir = paths::data_dir(&app)?;
    let path = paths::theme_path(&dir, &theme)?;
    read_str_if_exists(&path).await
}

#[tauri::command]
pub async fn write_theme<R: Runtime>(
    app: AppHandle<R>,
    theme: String,
    css: String,
) -> Result<(), String> {
    let dir = paths::data_dir(&app)?;
    let path = paths::theme_path(&dir, &theme)?;
    fsutil::atomic_write_async(path, css.into_bytes()).await
}

#[tauri::command]
pub async fn read_image_data_url(file_path: String) -> Result<String, String> {
    let ext = Path::new(&file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext_dot = format!(".{ext}");
    let mime = image_mime(&ext_dot);
    let bytes = tokio::fs::read(&file_path)
        .await
        .map_err(|e| format!("{file_path}: {e}"))?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{encoded}"))
}

#[derive(Serialize)]
pub struct InterfaceInfo {
    address: String,
    netmask: String,
    family: &'static str,
    internal: bool,
}

#[tauri::command]
pub fn get_interfaces() -> Result<BTreeMap<String, Vec<InterfaceInfo>>, String> {
    let mut out: BTreeMap<String, Vec<InterfaceInfo>> = BTreeMap::new();
    for iface in if_addrs::get_if_addrs().map_err(|e| e.to_string())? {
        let (address, netmask, family) = match &iface.addr {
            if_addrs::IfAddr::V4(v4) => (v4.ip.to_string(), v4.netmask.to_string(), "IPv4"),
            if_addrs::IfAddr::V6(v6) => (v6.ip.to_string(), v6.netmask.to_string(), "IPv6"),
        };
        let internal = iface.is_loopback();
        out.entry(iface.name).or_default().push(InterfaceInfo {
            address,
            netmask,
            family,
            internal,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn get_work_file_str<R: Runtime>(
    app: AppHandle<R>,
    path: String,
) -> Result<String, String> {
    let dir = paths::data_dir(&app)?;
    let config_path = paths::app_config_path(&dir);
    let profile_config_path = paths::profile_config_path(&dir);
    let diff_work_dir = read_diff_work_dir(&config_path);
    let current = read_current_profile(&profile_config_path);
    let full = resolve_file_path(&dir, &path, diff_work_dir, current.as_deref());
    tokio::fs::read_to_string(&full)
        .await
        .map_err(|e| format!("{}: {e}", full.display()))
}

#[tauri::command]
pub async fn set_work_file_str<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    content: String,
) -> Result<(), String> {
    let dir = paths::data_dir(&app)?;
    let config_path = paths::app_config_path(&dir);
    let profile_config_path = paths::profile_config_path(&dir);
    let diff_work_dir = read_diff_work_dir(&config_path);
    let current = read_current_profile(&profile_config_path);
    let full = resolve_file_path(&dir, &path, diff_work_dir, current.as_deref());
    fsutil::atomic_write_async(full, content.into_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_extensions_to_mime() {
        assert_eq!(image_mime(".jpg"), "image/jpeg");
        assert_eq!(image_mime(".jpeg"), "image/jpeg");
        assert_eq!(image_mime(".webp"), "image/webp");
        assert_eq!(image_mime(".gif"), "image/gif");
        assert_eq!(image_mime(".ico"), "image/x-icon");
        assert_eq!(image_mime(".icns"), "image/icns");
        assert_eq!(image_mime(".png"), "image/png");
        assert_eq!(image_mime(""), "image/png");
    }

    #[test]
    fn detects_absolute_paths_like_node() {
        assert!(is_absolute_path("/a/b"));
        assert!(is_absolute_path("C:\\a\\b"));
        assert!(is_absolute_path("c:\\x"));
        assert!(!is_absolute_path("a/b"));
        assert!(!is_absolute_path("C:/a")); // 仅 \ 视为 win 绝对路径，与 Node 一致
    }

    #[test]
    fn resolves_work_files_like_node() {
        let d = Path::new("/data");
        // 绝对路径原样返回
        assert_eq!(
            resolve_file_path(d, "/abs/x.yaml", false, None),
            Path::new("/abs/x.yaml")
        );
        assert_eq!(
            resolve_file_path(d, "C:\\abs\\x.yaml", true, None),
            Path::new("C:\\abs\\x.yaml")
        );
        // 非 diff：work 目录
        assert_eq!(
            resolve_file_path(d, "rel/x.yaml", false, None),
            Path::new("/data/work/rel/x.yaml")
        );
        // diff：work/{current or default}
        assert_eq!(
            resolve_file_path(d, "rel/x.yaml", true, None),
            Path::new("/data/work/default/rel/x.yaml")
        );
        assert_eq!(
            resolve_file_path(d, "rel/x.yaml", true, Some("abc")),
            Path::new("/data/work/abc/rel/x.yaml")
        );
    }

    #[test]
    fn reads_config_defaults_when_missing_or_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.yaml");
        let profile = dir.path().join("profile.yaml");

        assert!(!read_diff_work_dir(&config));
        assert_eq!(read_current_profile(&profile), None);

        std::fs::write(&config, "diffWorkDir: true\n").unwrap();
        std::fs::write(&profile, "current: abc\n").unwrap();
        assert!(read_diff_work_dir(&config));
        assert_eq!(read_current_profile(&profile).as_deref(), Some("abc"));

        std::fs::write(&config, ": not yaml [").unwrap();
        std::fs::write(&profile, ": not yaml [").unwrap();
        assert!(!read_diff_work_dir(&config));
        assert_eq!(read_current_profile(&profile), None);
    }
}

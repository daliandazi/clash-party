//! 应用图标与应用名（L3 part D）：getIconDataURL / getAppName。
//!
//! macOS：从 `.app` 的 Info.plist 读应用名，用 `sips` 把 icns 转成 png data url。
//! 其它平台 best-effort。对照 `src/main/utils/icon.ts` 与 `src/main/utils/appName.ts`。

use std::path::{Path, PathBuf};

use base64::Engine as _;
use tauri::{AppHandle, Runtime};

#[cfg(target_os = "macos")]
const DARWIN_DEFAULT_ICON: &[u8] = include_bytes!("../resources/default-darwindefaulticon.png");
#[cfg(target_os = "windows")]
const WINDOWS_DEFAULT_ICON: &[u8] = include_bytes!("../resources/default-windowsdefaulticon.png");
#[cfg(target_os = "macos")]
const OTHER_DEVICES_ICON: &[u8] = include_bytes!("../resources/default-otherdevicesicon.png");

fn data_url_from_png(bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:image/png;base64,{b64}")
}

// ---------------------------------------------------------------------------
// 纯函数：app path 探测（对照 icon.ts）
// ---------------------------------------------------------------------------

/// `isIOSApp`：`.app` 目录内没有 `Contents` 目录则视为 iOS app。
pub fn is_ios_app(app_path: &str) -> bool {
    let app_dir = if app_path.ends_with(".app") {
        app_path.to_string()
    } else if let Some(idx) = app_path.find(".app") {
        app_path[..idx + 4].to_string()
    } else {
        Path::new(app_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    !Path::new(&app_dir).join("Contents").exists()
}

fn has_ios_app_icon(app_path: &str) -> bool {
    let Ok(items) = std::fs::read_dir(app_path) else {
        return false;
    };
    items.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        lower.starts_with("appicon") && (ext == "png" || ext == "jpg" || ext == "jpeg")
    })
}

fn has_macos_app_icon(app_path: &str) -> bool {
    let resources = Path::new(app_path).join("Contents").join("Resources");
    if !resources.exists() {
        return false;
    }
    let Ok(items) = std::fs::read_dir(&resources) else {
        return false;
    };
    items.flatten().any(|entry| {
        Path::new(&entry.file_name())
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .as_deref()
            == Some("icns")
    })
}

/// `findBestAppPath`：沿路径找出最合适（带图标）的 `.app` / `.xpc`。
pub fn find_best_app_path(app_path: &str) -> Option<String> {
    if !app_path.contains(".app") && !app_path.contains(".xpc") {
        return None;
    }
    let parts: Vec<&str> = app_path.split(std::path::MAIN_SEPARATOR).collect();
    let mut app_paths: Vec<String> = Vec::new();
    for i in 0..parts.len() {
        if parts[i].ends_with(".app") || parts[i].ends_with(".xpc") {
            let full = parts[..=i].join(std::path::MAIN_SEPARATOR_STR);
            app_paths.push(full);
        }
    }
    if app_paths.is_empty() {
        return None;
    }
    if app_paths.len() == 1 {
        return Some(app_paths[0].clone());
    }
    for i in (0..app_paths.len()).rev() {
        let dir = &app_paths[i];
        if is_ios_app(dir) {
            if has_ios_app_icon(dir) {
                return Some(dir.clone());
            }
        } else if has_macos_app_icon(dir) {
            return Some(dir.clone());
        }
    }
    Some(app_paths[0].clone())
}

// ---------------------------------------------------------------------------
// Info.plist 读取（macOS）
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn read_plist_string(path: &Path) -> Option<plist::Value> {
    plist::Value::from_file(path).ok()
}

#[cfg(target_os = "macos")]
fn plist_string_get(value: &plist::Value, key: &str) -> Option<String> {
    value
        .as_dictionary()
        .and_then(|d| d.get(key))
        .and_then(|v| v.as_string().map(|s| s.to_string()))
}

/// `getAppName`：macOS 读 Info.plist 的 CFBundleDisplayName/CFBundleName。
pub async fn get_app_name<R: Runtime>(
    app: &AppHandle<R>,
    app_path: String,
) -> Result<String, String> {
    let _ = app;
    #[cfg(target_os = "macos")]
    {
        let target = match find_best_app_path(&app_path) {
            Some(t) => t,
            None => return Ok(String::new()),
        };
        let plist_path = if is_ios_app(&target) {
            Path::new(&target).join("Info.plist")
        } else {
            Path::new(&target).join("Contents").join("Info.plist")
        };
        if let Some(value) = read_plist_string(&plist_path)
            && let Some(name) = plist_string_get(&value, "CFBundleDisplayName")
                .or_else(|| plist_string_get(&value, "CFBundleName"))
        {
            return Ok(name);
        }
        Ok(String::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_path;
        Ok(String::new())
    }
}

/// `getIconDataURL`：macOS 用 sips 把 icns 转 png。
pub async fn get_icon_data_url<R: Runtime>(
    app: &AppHandle<R>,
    app_path: String,
) -> Result<String, String> {
    let _ = app;
    if app_path.is_empty() {
        #[cfg(target_os = "macos")]
        {
            return Ok(data_url_from_png(OTHER_DEVICES_ICON));
        }
        #[cfg(not(target_os = "macos"))]
        {
            return Ok(String::new());
        }
    }

    #[cfg(target_os = "macos")]
    {
        let path = if app_path == "mihomo" {
            std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            app_path
        };
        if !path.contains(".app") && !path.contains(".xpc") {
            return Ok(data_url_from_png(DARWIN_DEFAULT_ICON));
        }
        let Some(target) = find_best_app_path(&path) else {
            return Ok(data_url_from_png(DARWIN_DEFAULT_ICON));
        };
        let icns = find_icns(&target);
        let Some(icns) = icns else {
            return Ok(data_url_from_png(DARWIN_DEFAULT_ICON));
        };
        sips_to_png(&icns)
    }
    #[cfg(not(target_os = "macos"))]
    {
        // 已知限制（审查 m9-04）：Windows/Linux 的应用图标提取（PE .rsrc 解析 / .desktop 主题
        // 图标解析，对照 `src/main/utils/icon.ts` 的 file-icon-info 与 hicolor 解析）尚未在
        // Rust 侧实现，非 macOS 平台目前返回空字符串。此为平台性功能缺口，暂保持为空。
        let _ = app_path;
        Ok(String::new())
    }
}

#[cfg(target_os = "macos")]
fn find_icns(app_dir: &str) -> Option<PathBuf> {
    let resources = Path::new(app_dir).join("Contents").join("Resources");
    let Ok(items) = std::fs::read_dir(&resources) else {
        // iOS app：Flat 目录下的 AppIcon 可能不是 icns，返回 None
        return None;
    };
    items.flatten().find_map(|entry| {
        let p = entry.path();
        if Path::new(&entry.file_name())
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .as_deref()
            == Some("icns")
        {
            Some(p)
        } else {
            None
        }
    })
}

#[cfg(target_os = "macos")]
fn sips_to_png(icns: &Path) -> Result<String, String> {
    use std::process::Command;
    let tmp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let out_path = tmp.path().to_path_buf();
    let out = Command::new("sips")
        .args(["-s", "format", "png"])
        .arg(icns)
        .args(["--out"])
        .arg(&out_path)
        .output()
        .map_err(|e| format!("sips failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let bytes = std::fs::read(&out_path).map_err(|e| format!("read png: {e}"))?;
    Ok(data_url_from_png(&bytes))
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_app_name_cmd<R: Runtime>(
    app: AppHandle<R>,
    app_path: String,
) -> Result<String, String> {
    get_app_name(&app, app_path).await
}

#[tauri::command]
pub async fn get_icon_data_url_cmd<R: Runtime>(
    app: AppHandle<R>,
    app_path: String,
) -> Result<String, String> {
    get_icon_data_url(&app, app_path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ios_app_detection() {
        // 无 Contents 目录 → ios
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Foo.app");
        std::fs::create_dir_all(&app).unwrap();
        assert!(is_ios_app(&app.to_string_lossy()));
        // 有 Contents → 非 ios
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        assert!(!is_ios_app(&app.to_string_lossy()));
    }

    #[test]
    fn find_best_app_path_rejects_non_app() {
        assert_eq!(find_best_app_path("/usr/bin/ls"), None);
        assert_eq!(find_best_app_path("plain"), None);
    }

    #[test]
    fn find_best_app_path_single_segment() {
        let p = "/a/b/Foo.app/Contents/MacOS/Foo";
        let found = find_best_app_path(p).unwrap();
        assert!(found.ends_with("Foo.app"));
        assert!(found.contains(".app"));
    }
}

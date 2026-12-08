use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::paths;

/// 与 Node `process.platform` 取值保持一致，前端按这些字符串分支。
fn node_platform(os: &str) -> &str {
    match os {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

#[tauri::command]
pub fn get_version<R: Runtime>(app: AppHandle<R>) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn get_platform() -> String {
    node_platform(std::env::consts::OS).to_string()
}

#[tauri::command]
pub async fn read_text_file(file_path: String) -> Result<String, String> {
    tokio::fs::read_to_string(&file_path)
        .await
        .map_err(|e| format!("{file_path}: {e}"))
}

/// 对应 Electron `dialog.showOpenDialogSync`：取消时返回 None。
#[tauri::command]
pub async fn pick_files<R: Runtime>(
    app: AppHandle<R>,
    ext: Vec<String>,
    title: Option<String>,
    filter_name: Option<String>,
) -> Result<Option<Vec<String>>, String> {
    let exts: Vec<&str> = ext.iter().map(String::as_str).collect();
    let filter = filter_name.unwrap_or_else(|| format!("{} file", ext.join(",")));
    let mut dialog = app.dialog().file().add_filter(filter, &exts);
    // title 未传时用本地化默认标题（Electron 用 i18next.t('common.dialog.selectSubscriptionFile')）
    let title = match title {
        Some(t) => t,
        None => {
            let config = crate::config::app::get_app_config_value(&app, false)
                .await
                .unwrap_or_default();
            crate::i18n::t(
                crate::config::language(&config),
                "common.dialog.selectSubscriptionFile",
            )
        }
    };
    dialog = dialog.set_title(title);
    // blocking_* 不能在主线程调用；async command 运行在 tokio 线程池上
    let Some(files) = dialog.blocking_pick_files() else {
        return Ok(None);
    };
    files
        .into_iter()
        .map(|f| {
            f.into_path()
                .map(|p| p.to_string_lossy().into_owned())
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// 用系统默认程序打开订阅或覆写文件，对应 `src/main/sys/misc.ts` 的 openFile。
#[tauri::command]
pub fn open_data_file<R: Runtime>(
    app: AppHandle<R>,
    kind: String,
    id: String,
    ext: Option<String>,
) -> Result<(), String> {
    let dir = paths::data_dir(&app)?;
    let path = match kind.as_str() {
        "profile" => paths::profile_path(&dir, &id)?,
        "override" => paths::override_path(&dir, &id, ext.as_deref().unwrap_or("js"))?,
        _ => return Err(format!("invalid file type: {kind:?}")),
    };
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_rust_os_names_to_node_platform() {
        assert_eq!(node_platform("macos"), "darwin");
        assert_eq!(node_platform("windows"), "win32");
        assert_eq!(node_platform("linux"), "linux");
    }

    #[tokio::test]
    async fn read_text_file_returns_contents_and_reports_missing_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.yaml");
        std::fs::write(&file, "mode: rule\n").unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(read_text_file(path).await.unwrap(), "mode: rule\n");

        let missing = dir.path().join("missing").to_string_lossy().into_owned();
        assert!(
            read_text_file(missing)
                .await
                .unwrap_err()
                .contains("missing")
        );
    }
}

/// 只允许 http(s) 链接，防止前端被诱导打开 file:// 或自定义协议。
fn is_web_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// 用系统默认浏览器打开链接（文档、覆写仓库、Web 面板）。
/// WebView 里的 window.open 在 Tauri 中不会打开系统浏览器，所以走这里。
#[tauri::command]
pub fn open_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
    if !is_web_url(&url) {
        return Err(format!("只能打开网页链接：{url}"));
    }
    app.opener()
        .open_url(url.trim(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod open_url_tests {
    use super::is_web_url;

    #[test]
    fn only_http_links_allowed() {
        assert!(is_web_url("https://wiki.metacubex.one"));
        assert!(is_web_url(" HTTP://127.0.0.1:9090/ui "));
        assert!(!is_web_url("file:///etc/passwd"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("clash://install-config?url=x"));
    }
}

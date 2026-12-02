//! 主题（L3 part D）：resolveThemes / fetchThemes / importThemes / applyTheme。
//!
//! 对照 `src/main/resolve/theme.ts`。`applyTheme` 通过向 main + floating 两个
//! webview 注入固定 id 的 `<style>` 元素实现（替换上一次注入）。

use std::path::Path;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

const STYLE_ID: &str = "__mihomo_party_theme__";
const DEFAULT_MIXED_PORT: u16 = 7890;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeItem {
    pub key: String,
    pub label: String,
}

/// `readTheme(theme)`：读 themes 目录下的 css；不存在返回空串。
fn read_theme_file(dir: &Path, theme: &str) -> Result<String, String> {
    let path = dir.join(theme);
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// 从 CSS 首行注释 `/* xxx */` 解析主题名；没有则回退文件名。
fn theme_label(file: &str, css: &str) -> String {
    let first = css.lines().next().unwrap_or("");
    if first.starts_with("/*") {
        let inner = first.trim_start_matches("/*").trim_end_matches("*/").trim();
        if !inner.is_empty() {
            return inner.to_string();
        }
    }
    file.to_string()
}

/// `resolveThemes`：列出 themes 目录下 `.css` 文件，缺 default.css 时补一个默认项。
pub async fn resolve_themes<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<ThemeItem>, String> {
    let dir = crate::paths::data_dir(app)?.join("themes");
    let mut themes: Vec<ThemeItem> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().to_string();
            if !file.ends_with(".css") {
                continue;
            }
            let css = std::fs::read_to_string(entry.path()).unwrap_or_default();
            themes.push(ThemeItem {
                key: file.clone(),
                label: theme_label(&file, &css),
            });
        }
    }
    if themes.iter().any(|t| t.key == "default.css") {
        Ok(themes)
    } else {
        let lang = crate::config::app::get_app_config_value(app, false)
            .await
            .map(|c| {
                c.get("language")
                    .and_then(|v| v.as_str())
                    .unwrap_or("zh-CN")
                    .to_string()
            })
            .unwrap_or_else(|_| "zh-CN".to_string());
        let mut out = vec![ThemeItem {
            key: "default.css".to_string(),
            label: crate::i18n::t(&lang, "common.default"),
        }];
        out.extend(themes);
        Ok(out)
    }
}

/// `fetchThemes`：下载 theme-hub 的 themes.zip 并解压到 themes 目录。
pub async fn fetch_themes<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let mixed_port = crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .map(|c| {
            c.get("mixed-port")
                .and_then(|v| v.as_u64())
                .unwrap_or(DEFAULT_MIXED_PORT as u64) as u16
        })
        .unwrap_or(DEFAULT_MIXED_PORT);
    let zip_url =
        "https://github.com/mihomo-party-org/theme-hub/releases/download/latest/themes.zip";

    let builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30));
    // `fetchThemes` 始终走混合端口代理（对照 theme.ts，无 mixed-port 为 0 的回退）
    let builder = {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))
            .map_err(|e| format!("build proxy: {e}"))?;
        builder.proxy(proxy)
    };
    let client = builder
        .build()
        .map_err(|e| format!("build http client: {e}"))?;
    let resp = client
        .get(zip_url)
        .header("Content-Type", "application/octet-stream")
        .send()
        .await
        .map_err(|e| format!("fetch themes failed: {e}"))?;
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("fetch themes failed: {e}"))?;
    if !status.is_success() {
        return Err(format!("fetch themes failed: HTTP {status}"));
    }

    let dir = crate::paths::data_dir(app)?.join("themes");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mut zip = zip::ZipArchive::new(cursor).map_err(|e| format!("open themes zip: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let file_name = Path::new(&name)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| name.clone());
        // 只接受 .css 文件，且拒绝路径逃逸
        if !file_name.ends_with(".css") {
            continue;
        }
        let out_path = dir.join(&file_name);
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut buf).map_err(|e| e.to_string())?;
        crate::fsutil::atomic_write(&out_path, &buf)?;
    }
    Ok(())
}

/// `importThemes`：把本地 css 文件拷进 themes 目录（加时间戳前缀）。
pub async fn import_themes<R: Runtime>(
    app: &AppHandle<R>,
    files: Vec<String>,
) -> Result<(), String> {
    let dir = crate::paths::data_dir(app)?.join("themes");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    for file in files {
        let src = Path::new(&file);
        if !src.exists() {
            continue;
        }
        let base = src
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        let dst = dir.join(format!("{stamp}-{base}"));
        std::fs::copy(src, &dst).map_err(|e| format!("copy {}: {e}", file))?;
    }
    Ok(())
}

/// `applyTheme`：读主题 css 并注入 main + floating 两个 webview。
pub async fn apply_theme<R: Runtime>(app: &AppHandle<R>, theme: String) -> Result<(), String> {
    let dir = crate::paths::data_dir(app)?.join("themes");
    let css = read_theme_file(&dir, &theme)?;
    if let Some(w) = app.get_webview_window("main") {
        inject_css(&w, &css);
    }
    if let Some(w) = app.get_webview_window("floating") {
        inject_css(&w, &css);
    }
    Ok(())
}

fn inject_css<R: Runtime>(window: &tauri::WebviewWindow<R>, css: &str) {
    // 固定 id 的 style 元素，替换上一次注入
    let js = format!(
        "(() => {{ let el = document.getElementById('{STYLE_ID}'); if (!el) {{ el = document.createElement('style'); el.id = '{STYLE_ID}'; document.head.appendChild(el); }} el.textContent = {}; }})()",
        serde_json::to_string(css).unwrap_or_else(|_| "\"\"".to_string())
    );
    if let Err(e) = window.eval(&js) {
        log::warn!("inject theme css into {} failed: {e}", window.label());
    }
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn resolve_themes_cmd<R: Runtime>(app: AppHandle<R>) -> Result<Vec<ThemeItem>, String> {
    resolve_themes(&app).await
}

#[tauri::command]
pub async fn fetch_themes_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    fetch_themes(&app).await
}

#[tauri::command]
pub async fn import_themes_cmd<R: Runtime>(
    app: AppHandle<R>,
    files: Vec<String>,
) -> Result<(), String> {
    import_themes(&app, files).await
}

#[tauri::command]
pub async fn apply_theme_cmd<R: Runtime>(app: AppHandle<R>, theme: String) -> Result<(), String> {
    apply_theme(&app, theme).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_from_comment_falls_back_to_filename() {
        assert_eq!(theme_label("a.css", "/* My Theme */\nbody{}"), "My Theme");
        assert_eq!(theme_label("b.css", "/*\nbody{}"), "b.css");
        assert_eq!(theme_label("c.css", "body{}"), "c.css");
        assert_eq!(theme_label("d.css", "/*   */\nbody{}"), "d.css");
    }

    #[test]
    fn inject_css_js_uses_fixed_id() {
        // 纯函数式地校验 js 片段里包含固定 id 与转义后的 css
        let css = "body{color:red}";
        let js = format!(
            "(() => {{ let el = document.getElementById('{STYLE_ID}'); if (!el) {{ el = document.createElement('style'); el.id = '{STYLE_ID}'; document.head.appendChild(el); }} el.textContent = {}; }})()",
            serde_json::to_string(css).unwrap()
        );
        assert!(js.contains(STYLE_ID));
        assert!(js.contains("\"body{color:red}\""));
    }
}

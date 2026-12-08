//! 代码编辑器窗口：订阅 / 覆写 / 规则 / PAC 等大段文本只能在 Monaco 里改，
//! 360 宽的托盘弹窗放不下。按需创建、关闭即销毁，不常驻内存。
//!
//! 每次打开只编辑一个目标，目标通过 URL hash 传给前端（`editor.html#kind=...&id=...`），
//! 已打开时换目标就重新导航，不新建第二个窗口。

use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

const EDITOR: &str = "editor";
const WIDTH: f64 = 820.0;
const HEIGHT: f64 = 620.0;

/// 编辑目标。`kind` 由前端解释（profile / override / rule / pac / provider …），
/// 这里只做安全的 URL 拼接，不解析业务含义。
/// `extra` 是前端用 URLSearchParams 编好的附加参数（如 provider 的 path/format），
/// 只允许 URL 安全字符，其余一律丢弃，防止注入别的 hash 片段。
fn editor_url(kind: &str, id: &str, title: &str, extra: &str) -> String {
    let mut url = format!(
        "editor.html#kind={}&id={}&title={}",
        urlencode(kind),
        urlencode(id),
        urlencode(title)
    );
    let extra = sanitize_query(extra);
    if !extra.is_empty() {
        url.push('&');
        url.push_str(&extra);
    }
    url
}

/// 保留已编码查询串里的合法字符（unreserved、%、=、&、+），去掉其它字符。
fn sanitize_query(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.~%=&+".contains(*c))
        .collect()
}

/// 最小的百分号编码：只保留 RFC 3986 unreserved 字符，其余按 UTF-8 字节编码。
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 打开（或切换）编辑器窗口。托盘弹窗随即收起，避免挡在编辑器前面。
#[tauri::command]
pub fn open_editor<R: Runtime>(
    app: AppHandle<R>,
    kind: String,
    id: String,
    title: Option<String>,
    extra: Option<String>,
) -> Result<(), String> {
    let title = title.unwrap_or_default();
    let url = editor_url(&kind, &id, &title, extra.as_deref().unwrap_or(""));
    crate::popover::hide(&app);
    if let Some(w) = app.get_webview_window(EDITOR) {
        // 已打开：换目标后重新加载页面，保证编辑器状态与新目标一致
        let target = format!("{}{}", base_url(&w), url);
        let _ = w.eval(format!(
            "window.location.replace({})",
            serde_json::to_string(&target).map_err(|e| e.to_string())?
        ));
        let _ = w.set_title(&window_title(&title));
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let w = WebviewWindowBuilder::new(&app, EDITOR, WebviewUrl::App(url.into()))
        .title(window_title(&title))
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(560.0, 400.0)
        .resizable(true)
        .center()
        .focused(true)
        .build()
        .map_err(|e| e.to_string())?;
    let _ = w.set_focus();
    Ok(())
}

/// 关闭编辑器（保存后由前端调用）：销毁窗口，释放 WebView。
#[tauri::command]
pub fn close_editor<R: Runtime>(app: AppHandle<R>) {
    if let Some(w) = app.get_webview_window(EDITOR) {
        let _ = w.destroy();
    }
}

fn window_title(title: &str) -> String {
    if title.is_empty() {
        "编辑 — Clash Party".to_string()
    } else {
        format!("{title} — Clash Party")
    }
}

/// 当前页面 URL 去掉文件名部分，用于拼出同源的 editor.html 地址
/// （dev 是 http://localhost:5173/，打包后是 tauri://localhost/）。
fn base_url<R: Runtime>(w: &tauri::WebviewWindow<R>) -> String {
    match w.url() {
        Ok(u) => {
            let s = u.as_str();
            let no_hash = s.split('#').next().unwrap_or(s);
            match no_hash.rfind('/') {
                Some(i) => no_hash[..=i].to_string(),
                None => no_hash.to_string(),
            }
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_reserved_and_unicode() {
        assert_eq!(urlencode("a b&c=d"), "a%20b%26c%3Dd");
        assert_eq!(urlencode("订阅"), "%E8%AE%A2%E9%98%85");
        assert_eq!(urlencode("Az09-_.~"), "Az09-_.~");
    }

    #[test]
    fn builds_hash_url() {
        assert_eq!(
            editor_url("profile", "1a03e", "ky", ""),
            "editor.html#kind=profile&id=1a03e&title=ky"
        );
        assert_eq!(
            editor_url("override", "x y", "", ""),
            "editor.html#kind=override&id=x%20y&title="
        );
        assert_eq!(
            editor_url("provider", "p", "p", "path=a%2Fb&format=MrsRule"),
            "editor.html#kind=provider&id=p&title=p&path=a%2Fb&format=MrsRule"
        );
    }

    #[test]
    fn extra_drops_unsafe_chars() {
        assert_eq!(sanitize_query("a=1&b=<script>#x"), "a=1&b=scriptx");
    }

    #[test]
    fn window_title_falls_back() {
        assert_eq!(window_title(""), "编辑 — Clash Party");
        assert_eq!(window_title("ky"), "ky — Clash Party");
    }
}

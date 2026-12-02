//! `.cpx` 文件的命令行定位与读取，语义对照 `src/main/resolve/plugin/file.ts`。

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, Runtime};

use super::constants::MAX_PLUGIN_FILE_BYTES;

/// `findPluginFile`：挑出 args 里第一个 `.cpx`（大小写不敏感）且非 `-` 开头、非 URL 的参数。
pub fn find_plugin_file(args: &[String]) -> Option<String> {
    args.iter().find_map(|arg| {
        if arg.starts_with('-') || arg.contains("://") {
            return None;
        }
        if Path::new(arg)
            .extension()
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
            == Some(std::ffi::OsStr::new("cpx"))
        {
            Some(arg.clone())
        } else {
            None
        }
    })
}

fn is_cpx(path: &Path) -> bool {
    path.extension().map(|e| e.to_ascii_lowercase()).as_deref() == Some(std::ffi::OsStr::new("cpx"))
}

/// 与 TS `extname(filePath).toLowerCase() !== '.cpx'` 一致。
#[derive(Debug)]
pub struct PluginFilePayload {
    pub name: String,
    pub file_bytes_b64: String,
}

/// `readPluginFile`：校验扩展名、大小上限，读满 `MAX+1` 字节防 stat 后增长绕过。
pub fn read_plugin_file(file_path: &str) -> Result<PluginFilePayload, String> {
    let path = PathBuf::from(file_path);
    if !is_cpx(&path) {
        return Err("Unsupported plugin file type".to_string());
    }
    let resolved = std::fs::canonicalize(&path).unwrap_or(path.clone());
    let meta = std::fs::metadata(&resolved).map_err(|e| format!("{}: {e}", file_path))?;
    if !meta.is_file() {
        return Err("Plugin path is not a file".to_string());
    }
    if meta.len() > MAX_PLUGIN_FILE_BYTES as u64 {
        return Err("Plugin file too large".to_string());
    }

    let bytes = std::fs::read(&resolved).map_err(|e| format!("{}: {e}", file_path))?;
    // 再读一次实际内容（stat 后文件可能增长），超过上限即拒。
    if bytes.len() > MAX_PLUGIN_FILE_BYTES {
        return Err("Plugin file too large".to_string());
    }
    let name = resolved
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(PluginFilePayload {
        name,
        file_bytes_b64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
    })
}

/// `open-file` / second-instance 入口：从命令行 args 里找 .cpx 文件，读文件并向渲染层发
/// `openPluginFile` 事件（payload 为 `{ name, fileBytesB64 }`）。
/// 找不到 .cpx 或读取失败时静默返回（对照 Electron 只在明确是 plugin-file 时发事件）。
pub async fn emit_open_plugin_file<R: Runtime>(app: &AppHandle<R>, args: &[String]) {
    let Some(file_path) = find_plugin_file(args) else {
        return;
    };
    let payload = tokio::task::spawn_blocking(move || read_plugin_file(&file_path))
        .await
        .ok()
        .and_then(|r| r.ok());
    if let Some(p) = payload {
        let _ = app.emit(
            "openPluginFile",
            serde_json::json!({ "name": p.name, "fileBytesB64": p.file_bytes_b64 }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_cpx_anywhere_in_argv_case_insensitive() {
        let args = vec![
            "app".to_string(),
            "--flag".to_string(),
            "/tmp/provider.CPX".to_string(),
        ];
        assert_eq!(
            find_plugin_file(&args).as_deref(),
            Some("/tmp/provider.CPX")
        );
    }

    #[test]
    fn ignores_flags_and_urls() {
        let args = vec![
            "app".to_string(),
            "--config=provider.cpx".to_string(),
            "clash://install-plugin?url=app.cpx".to_string(),
        ];
        assert_eq!(find_plugin_file(&args), None);
    }

    #[test]
    fn reads_name_and_b64_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("provider.cpx");
        std::fs::write(&p, b"{\"magic\":\"CPXF\"}").unwrap();
        let payload = read_plugin_file(p.to_str().unwrap()).unwrap();
        assert_eq!(payload.name, "provider.cpx");
        assert_eq!(
            String::from_utf8(
                base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    &payload.file_bytes_b64
                )
                .unwrap()
            )
            .unwrap(),
            "{\"magic\":\"CPXF\"}"
        );
    }

    #[test]
    fn rejects_non_cpx_file() {
        let err = read_plugin_file("provider.json").unwrap_err();
        assert!(err.to_lowercase().contains("unsupported"), "{err}");
    }

    #[test]
    fn rejects_over_limit_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.cpx");
        std::fs::write(&p, vec![0u8; MAX_PLUGIN_FILE_BYTES + 1]).unwrap();
        let err = read_plugin_file(p.to_str().unwrap()).unwrap_err();
        assert!(err.to_lowercase().contains("too large"), "{err}");
    }
}

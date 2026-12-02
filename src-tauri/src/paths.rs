//! 数据目录内的文件路径，与 `src/main/utils/dirs.ts` 保持一致。
//! 数据目录与传给 node-backend 的 `NODE_BACKEND_DATA_DIR` 相同（Tauri `app_data_dir()`）。

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

pub fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

/// id 来自前端，拼进路径前必须保证它只是一个文件名。
fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\', '\0']) {
        return Err(format!("invalid id: {id:?}"));
    }
    Ok(())
}

pub fn app_config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("config.yaml")
}

pub fn profile_path(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(data_dir.join("profiles").join(format!("{id}.yaml")))
}

pub fn override_path(data_dir: &Path, id: &str, ext: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    if !matches!(ext, "js" | "yaml" | "log") {
        return Err(format!("invalid override ext: {ext:?}"));
    }
    Ok(data_dir.join("override").join(format!("{id}.{ext}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_paths_like_dirs_ts() {
        let d = Path::new("/data");
        assert_eq!(app_config_path(d), Path::new("/data/config.yaml"));
        assert_eq!(
            profile_path(d, "18c0a1b2").unwrap(),
            Path::new("/data/profiles/18c0a1b2.yaml")
        );
        assert_eq!(
            override_path(d, "abc", "js").unwrap(),
            Path::new("/data/override/abc.js")
        );
    }

    #[test]
    fn rejects_ids_that_escape_the_directory() {
        let d = Path::new("/data");
        for id in ["", ".", "..", "../x", "a/b", "a\\b", "a\0b"] {
            assert!(profile_path(d, id).is_err(), "{id:?} should be rejected");
            assert!(
                override_path(d, id, "js").is_err(),
                "{id:?} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_unknown_override_ext() {
        assert!(override_path(Path::new("/data"), "abc", "sh").is_err());
    }
}

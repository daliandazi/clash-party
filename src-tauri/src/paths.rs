//! 数据目录内的文件路径，与 `src/main/utils/dirs.ts` 保持一致。
//! 数据目录为 Tauri `app_data_dir()`。

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

pub fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

static DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// 在 setup 里记录数据目录，供不持有 AppHandle 的路径函数（如 `core_path`）使用。
pub fn init_data_dir<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(d) = data_dir(app) {
        let _ = DATA_DIR.set(d);
    }
}

/// 按需下载的内核（Smart 内核不随安装包分发）。
pub const DOWNLOADED_CORES: [&str; 1] = ["mihomo-smart"];

/// 按需下载的内核所在目录：`data/cores`。
pub fn downloaded_core_dir() -> Option<PathBuf> {
    DATA_DIR.get().map(|d| d.join("cores"))
}

/// data_dir 下的一个子路径（按文件名拼接）。
pub fn data_dir_join(data_dir: &Path, name: &str) -> PathBuf {
    data_dir.join(name)
}

/// id/theme 来自前端，拼进路径前必须保证它只是一个文件名。
pub(crate) fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\', '\0']) {
        return Err(format!("invalid id: {id:?}"));
    }
    Ok(())
}

pub fn app_config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("config.yaml")
}

pub fn profile_config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("profile.yaml")
}

pub fn profile_path(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(data_dir.join("profiles").join(format!("{id}.yaml")))
}

pub fn rule_path(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    Ok(data_dir.join("rules").join(format!("{id}.yaml")))
}

pub fn theme_path(data_dir: &Path, theme: &str) -> Result<PathBuf, String> {
    validate_id(theme)?;
    Ok(data_dir.join("themes").join(theme))
}

pub fn override_path(data_dir: &Path, id: &str, ext: &str) -> Result<PathBuf, String> {
    validate_id(id)?;
    if !matches!(ext, "js" | "yaml" | "log") {
        return Err(format!("invalid override ext: {ext:?}"));
    }
    Ok(data_dir.join("override").join(format!("{id}.{ext}")))
}

/// `diffWorkDir` 为真时工作目录按 profile 区分，否则直接用 `work`。
pub fn work_dir(data_dir: &Path, diff_work_dir: bool, current: Option<&str>) -> PathBuf {
    let work = data_dir.join("work");
    if diff_work_dir {
        work.join(current.unwrap_or("default"))
    } else {
        work
    }
}

pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// `mihomoTestDir()`：`data/test`（内核 `-t` 校验的 `-d` 参数）。
pub fn test_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("test")
}

/// `mihomoCorePath(core)`：内核二进制路径（Windows 加 `.exe`）。
pub fn core_path(core: &str) -> PathBuf {
    let exe = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let file = format!("{core}{exe}");
    let bundled = core_dir().join(&file);
    // Smart 内核不打包：安装包里没有时用数据目录里下载的那份（dev 模式 extra/sidecar 里仍有）
    if DOWNLOADED_CORES.contains(&core)
        && !bundled.exists()
        && let Some(dir) = downloaded_core_dir()
    {
        return dir.join(file);
    }
    bundled
}

/// 资源目录：打包时为 `Contents/Resources`，dev 模式为项目根 `extra`。
/// 与 `src/main/utils/dirs.ts` 的 `resourcesDir()` 一致。
fn resources_dir() -> PathBuf {
    let exe_path = std::env::current_exe().unwrap_or_default();
    let Some(exe_dir) = exe_path.parent() else {
        return PathBuf::from("extra");
    };
    let is_bundled = exe_dir.to_string_lossy().contains(".app/Contents/MacOS");
    if is_bundled {
        exe_dir
            .parent()
            .map(|p| p.join("Resources"))
            .unwrap_or_else(|| exe_dir.join("Resources"))
    } else {
        let workspace = exe_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .unwrap_or(exe_dir);
        workspace.join("extra")
    }
}

/// 资源里的 `files/` 目录（helper 等），与 `src/main/utils/dirs.ts` 的 `resourcesFilesDir()` 一致。
pub fn resources_files_dir() -> PathBuf {
    resources_dir().join("files")
}

/// 内核目录：打包时为 exe 同级目录，dev 模式为 `extra/sidecar`。
/// 与 `src/main/utils/dirs.ts` 的 `mihomoCoreDir()` 一致。
pub fn core_dir() -> PathBuf {
    let exe_path = std::env::current_exe().unwrap_or_default();
    let Some(exe_dir) = exe_path.parent() else {
        return PathBuf::from("extra/sidecar");
    };
    let is_bundled = exe_dir.to_string_lossy().contains(".app/Contents/MacOS");
    if is_bundled {
        exe_dir.to_path_buf()
    } else {
        // dev 模式：exe 在 src-tauri/target/debug/，向上三级到项目根，再进 extra/sidecar
        let workspace = exe_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .unwrap_or(exe_dir);
        workspace.join("extra").join("sidecar")
    }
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

    #[test]
    fn builds_rule_theme_and_profile_config_paths() {
        let d = Path::new("/data");
        assert_eq!(profile_config_path(d), Path::new("/data/profile.yaml"));
        assert_eq!(
            rule_path(d, "18c0a1b2").unwrap(),
            Path::new("/data/rules/18c0a1b2.yaml")
        );
        assert_eq!(
            theme_path(d, "default.css").unwrap(),
            Path::new("/data/themes/default.css")
        );
    }

    #[test]
    fn theme_rejects_ids_that_escape_the_directory() {
        for theme in ["", "..", "../x", "a/b", "a\\b"] {
            assert!(theme_path(Path::new("/data"), theme).is_err(), "{theme:?}");
        }
    }

    #[test]
    fn work_dir_depends_on_diff_work_dir_and_current() {
        let d = Path::new("/data");
        assert_eq!(work_dir(d, false, None), Path::new("/data/work"));
        assert_eq!(work_dir(d, false, Some("abc")), Path::new("/data/work"));
        assert_eq!(work_dir(d, true, None), Path::new("/data/work/default"));
        assert_eq!(work_dir(d, true, Some("abc")), Path::new("/data/work/abc"));
    }

    #[test]
    fn builds_log_dir() {
        assert_eq!(log_dir(Path::new("/data")), Path::new("/data/logs"));
    }
}

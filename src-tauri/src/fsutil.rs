//! 原子写文件：先在目标文件同目录写临时文件，再 rename 覆盖，失败不破坏原文件。

use std::io::Write;
use std::path::Path;

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let label = path.to_string_lossy().into_owned();
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| format!("{label}: {e}"))?;
    tmp.write_all(bytes).map_err(|e| format!("{label}: {e}"))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| format!("{label}: {e}"))?;
    tmp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// async 命令里调用：把同步 IO 放到阻塞线程池，避免占住 tokio worker。
pub async fn atomic_write_async(path: std::path::PathBuf, bytes: Vec<u8>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || atomic_write(&path, &bytes))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.txt");
        std::fs::write(&target, "old").unwrap();

        atomic_write(&target, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        // 临时文件不应残留
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn failure_keeps_the_original_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.txt");
        std::fs::write(&target, "old").unwrap();

        // 目标路径的父目录不存在时写失败
        let bad = dir.path().join("missing").join("b.txt");
        assert!(atomic_write(&bad, b"new").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "old");
    }
}

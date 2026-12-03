//! 内核进程辅助，语义对照 `src/main/core/process.ts`（L2 part A）。

use std::path::Path;
use std::time::Duration;

/// 内核就绪探测重试次数 / 间隔。
const CORE_READY_MAX_RETRIES: u32 = 30;
const CORE_READY_RETRY_INTERVAL_MS: u64 = 100;

/// `getMihomoIpcPath`：动态生成内核 IPC 路径（unix socket / Windows 命名管道）。
///
/// 管理内核的进程现在是 Rust 自身，因此用 Rust 进程 pid（替代 TS 的 `process.pid`）。
/// Windows 下按 `getSessionAdminStatus()` 区分 `mihomo-admin` / `mihomo-user` 管道。
pub fn get_mihomo_ipc_path() -> String {
    let pid = std::process::id();
    if cfg!(target_os = "windows") {
        let is_admin = crate::admin::get_session_admin_status();
        let prefix = if is_admin {
            "mihomo-admin"
        } else {
            "mihomo-user"
        };
        let session_id = std::env::var("SESSIONNAME")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "default".to_string());
        format!(r"\\.\pipe\MihomoParty\{prefix}-{session_id}-{pid}")
    } else {
        #[cfg(unix)]
        let uid = unsafe { libc::getuid() };
        #[cfg(not(unix))]
        let uid = 0u32;
        format!("/tmp/mihomo-party-{uid}-{pid}.sock")
    }
}

/// `cleanupSocketFile`：清理旧 IPC socket / Windows 命名管道。
pub async fn cleanup_socket_file(data_dir: &Path) {
    if cfg!(target_os = "windows") {
        cleanup_windows_named_pipes(false).await;
        // 旧 pid 文件指向的内核退出后，其占用的 pipe 也会释放；这里无需额外处理
        let _ = data_dir;
    } else {
        cleanup_unix_sockets().await;
    }
}

#[cfg(unix)]
async fn cleanup_unix_sockets() {
    let sockets = [
        "/tmp/mihomo-party.sock".to_string(),
        "/tmp/mihomo-party-admin.sock".to_string(),
        format!("/tmp/mihomo-party-{}.sock", unsafe { libc::getuid() }),
    ];
    for socket in sockets {
        if Path::new(&socket).exists() {
            if let Err(e) = tokio::fs::remove_file(&socket).await {
                log::warn!("Failed to cleanup socket file {socket}: {e}");
            } else {
                log::info!("Cleaned up socket file: {socket}");
            }
        }
    }
}

#[cfg(not(unix))]
async fn cleanup_unix_sockets() {}

/// `cleanupWindowsNamedPipes(thorough)`：清理占用 pipe 的旧 mihomo 进程。
/// thorough=true 走 PowerShell 慢路径，仅在外部控制器监听冲突时使用。
async fn cleanup_windows_named_pipes(thorough: bool) {
    #[cfg(target_os = "windows")]
    {
        if !thorough {
            // 快路径：tasklist 找 mihomo 进程并 terminate
            let pids = list_mihomo_pids().await;
            if !pids.is_empty() {
                for pid in pids {
                    terminate_process(pid).await;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            return;
        }
        // 慢路径：PowerShell JSON（对照 TS 的实现）
        let out = tokio::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Get-Process | Where-Object {$_.ProcessName -like '*mihomo*'} | Select-Object Id,ProcessName | ConvertTo-Json",
            ])
            .output()
            .await;
        match out {
            Ok(o) if !o.stdout.is_empty() => {
                let stdout = String::from_utf8_lossy(&o.stdout).to_string();
                log::info!("Found potential pipe-blocking processes: {stdout}");
                if let Ok(Value::Array(v)) = serde_json::from_str::<serde_json::Value>(&stdout) {
                    for proc in v {
                        if let Some(pid) = proc.get("Id").and_then(|p| p.as_u64()) {
                            if pid != u64::from(std::process::id()) {
                                terminate_process(pid as u32).await;
                            }
                        }
                    }
                } else {
                    fallback_text_parsing(&stdout).await;
                }
            }
            Ok(_) => {}
            Err(e) => log::warn!("Failed to check mihomo processes: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(1000)).await;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = thorough;
    }
}

#[cfg(target_os = "windows")]
async fn list_mihomo_pids() -> Vec<u32> {
    let out = match tokio::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq mihomo*", "/FO", "CSV", "/NH"])
        .output()
        .await
    {
        Ok(o) => o.stdout,
        Err(e) => {
            log::warn!("Lightweight pipe cleanup failed: {e}");
            return Vec::new();
        }
    };
    let stdout = String::from_utf8_lossy(&out);
    let mut pids = Vec::new();
    for line in stdout.split('\n') {
        if let Some(cap) = line
            .split(',')
            .nth(1)
            .and_then(|s| s.trim().trim_matches('"').parse::<u32>().ok())
        {
            if cap != std::process::id() {
                pids.push(cap);
            }
        }
    }
    pids
}

#[cfg(target_os = "windows")]
async fn terminate_process(pid: u32) {
    let res = tokio::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .output()
        .await;
    if let Ok(o) = res {
        if o.status.success() {
            log::info!("Terminated process {pid} to free pipe");
        }
    }
}

#[cfg(target_os = "windows")]
async fn fallback_text_parsing(stdout: &str) {
    for line in stdout.split('\n').filter(|l| l.contains("mihomo")) {
        if let Some(pid) = line
            .bytes()
            .filter(|b| b.is_ascii_digit())
            .map(|b| b as char)
            .collect::<String>()
            .parse::<u32>()
            .ok()
        {
            if pid != std::process::id() {
                terminate_process(pid).await;
            }
        }
    }
}

/// `validateWindowsPipeAccess`：TS 里是 no-op（只打日志），这里保持同样行为。
pub async fn validate_windows_pipe_access(_pipe_path: &str) {
    log::info!("Validating pipe access for: {_pipe_path}");
}

/// `waitForCoreReady`：反复请求内核 `/` 直到就绪（最多 30 次，每次间隔 100ms）。
pub async fn wait_for_core_ready() {
    for i in 0..CORE_READY_MAX_RETRIES {
        match crate::mihomo_api::bridge_http_request(vec![
            serde_json::Value::String("GET".into()),
            serde_json::Value::String("/".into()),
            serde_json::Value::Null,
        ])
        .await
        {
            Ok(_) => {
                log::info!(
                    "Core ready after {} attempts ({}ms)",
                    i + 1,
                    (i + 1) * CORE_READY_RETRY_INTERVAL_MS as u32
                );
                return;
            }
            Err(_) => {
                if i == 0 {
                    log::info!("Waiting for core to be ready...");
                }
                if i == CORE_READY_MAX_RETRIES - 1 {
                    log::warn!(
                        "Core not ready after {CORE_READY_MAX_RETRIES} attempts, proceeding anyway"
                    );
                    return;
                }
                tokio::time::sleep(Duration::from_millis(CORE_READY_RETRY_INTERVAL_MS)).await;
            }
        }
    }
}

/// 内核进程名（去扩展名、小写），与 TS `normalizeProcessName` 一致。
pub fn normalize_process_name(name: &str) -> String {
    let base = name
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string();
    base.trim_end_matches(".exe").to_ascii_lowercase()
}

/// `verifyProcessOwner`：确认 `pid` 属于已知的 mihomo 进程。
///
/// 只在 unix / windows 上实现（对照 TS 用 `ps` / `tasklist`）；其它平台返回 false。
pub async fn verify_process_owner(pid: u32, expected_names: &[&str]) -> bool {
    if !process_alive(pid).await {
        return false;
    }
    let name = actual_process_name(pid).await;
    if name.is_empty() {
        return false;
    }
    let normalized = normalize_process_name(&name);
    expected_names
        .iter()
        .any(|n| normalize_process_name(n) == normalized)
}

async fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        rc == 0
    }
    #[cfg(windows)]
    {
        return actual_process_name(pid).await.contains("mihomo");
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        return false;
    }
}

async fn actual_process_name(pid: u32) -> String {
    #[cfg(target_os = "windows")]
    {
        let out = tokio::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .await;
        match out {
            Ok(o) => {
                let stdout = String::from_utf8_lossy(&o.stdout).to_string();
                // 匹配 `^"([^"]+)","(\d+)"`
                let mut it = stdout.split(',');
                let name = it
                    .next()
                    .map(|s| s.trim().trim_matches('"').to_string())
                    .unwrap_or_default();
                let parsed = it
                    .next()
                    .and_then(|s| s.trim().trim_matches('"').parse::<u32>().ok());
                if parsed == Some(pid) {
                    name
                } else {
                    String::new()
                }
            }
            Err(_) => String::new(),
        }
    }
    #[cfg(unix)]
    {
        let out = tokio::process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .await;
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout)
                .trim()
                .split('\n')
                .next()
                .unwrap_or("")
                .to_string(),
            Err(_) => String::new(),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_process_names_like_ts() {
        assert_eq!(normalize_process_name("/usr/bin/mihomo"), "mihomo");
        assert_eq!(normalize_process_name("Mihomo.exe"), "mihomo");
        assert_eq!(normalize_process_name("mihomo-alpha"), "mihomo-alpha");
        assert_eq!(normalize_process_name(" mihomo "), "mihomo");
    }

    #[test]
    fn ipc_path_has_expected_shape() {
        let path = get_mihomo_ipc_path();
        if cfg!(target_os = "windows") {
            assert!(
                path.starts_with(r"\\.\pipe\MihomoParty\mihomo-user-"),
                "{path}"
            );
        } else {
            assert!(path.starts_with("/tmp/mihomo-party-"), "{path}");
            assert!(path.ends_with(".sock"), "{path}");
        }
    }
}

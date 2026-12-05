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
        crate::core_process::unix_ipc_path(uid, pid)
    }
}

/// 进程是否存在。`kill(pid, 0)` 对 root 进程返回 EPERM（没有权限发信号，但进程在），
/// 必须当作「存在」：TUN 用的 setuid 内核以 root 运行，之前把 EPERM 当成已退出，
/// 重启时不等旧内核退出就启动新内核，端口和 socket 都被占用，切换 / 重启内核全部失败。
pub fn pid_exists(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: 信号 0 不发送任何信号，只检查进程
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// 内核 socket 的「代次」：每次启动内核前加 1，socket 文件名随之变化。
///
/// 原因：TUN 需要 setuid root 的内核，它创建的 socket 文件属主是 root，
/// 普通权限的 app 删不掉；下一次启动内核再用同一个文件名就 `bind: address already in use`，
/// 切换内核、重启内核全部失败（2026-12-05 实测）。换新文件名就不会冲突。
static IPC_GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 换一个新的 socket 文件名（启动内核前调用）。
pub fn next_ipc_generation() {
    IPC_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// Unix socket 路径：`/tmp/mihomo-party-{uid}-{pid}.sock`，第 2 代起追加 `-{代次}`。
pub fn unix_ipc_path(uid: u32, pid: u32) -> String {
    match IPC_GENERATION.load(std::sync::atomic::Ordering::SeqCst) {
        0 | 1 => format!("/tmp/mihomo-party-{uid}-{pid}.sock"),
        g => format!("/tmp/mihomo-party-{uid}-{pid}-{g}.sock"),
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
        pid_exists(pid)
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

    #[cfg(unix)]
    #[test]
    fn pid_exists_counts_root_processes() {
        // launchd（pid 1）属于 root：普通用户 kill(1, 0) 得 EPERM，但它当然存在
        assert!(pid_exists(1));
        assert!(pid_exists(std::process::id()));
        assert!(!pid_exists(999_999));
    }

    #[test]
    fn ipc_path_changes_per_generation() {
        let before = unix_ipc_path(501, 42);
        next_ipc_generation();
        next_ipc_generation();
        let after = unix_ipc_path(501, 42);
        assert_ne!(before, after);
        assert!(after.starts_with("/tmp/mihomo-party-501-42-"), "{after}");
        assert!(after.ends_with(".sock"), "{after}");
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

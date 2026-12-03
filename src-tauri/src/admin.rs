//! 管理员权限检测（对照 `src/main/core/admin.ts`）。

#[cfg(target_os = "windows")]
use std::sync::{LazyLock, Mutex};

#[cfg(target_os = "windows")]
use std::time::Duration;
#[cfg(target_os = "windows")]
use tokio::process::Command;

/// 单次提权探测的超时（对照 TS `execFile(..., { timeout: 1500 })`）。
#[cfg(target_os = "windows")]
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// admin 状态在进程生命周期内不变，永久缓存。
#[cfg(target_os = "windows")]
static ADMIN_PRIVILEGE: LazyLock<Mutex<Option<bool>>> = LazyLock::new(|| Mutex::new(None));

#[cfg(target_os = "windows")]
pub async fn check_admin_privileges() -> Result<bool, String> {
    if let Some(v) = *ADMIN_PRIVILEGE.lock().map_err(|e| e.to_string())? {
        return Ok(v);
    }

    // fltmc，超时 1500ms（对照 TS 的 timeout: 1500）；失败再用 net session 兜底。
    let fltmc = tokio::time::timeout(PROBE_TIMEOUT, Command::new("fltmc").output())
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| o.status.success());
    let fallback = || async {
        tokio::time::timeout(
            PROBE_TIMEOUT,
            Command::new("net").args(["session"]).output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| o.status.success())
    };

    let result = match fltmc {
        Ok(true) => {
            log::info!("Admin privileges confirmed via fltmc");
            true
        }
        Ok(false) => {
            log::debug!("fltmc failed, trying net session as fallback");
            match fallback().await {
                Ok(true) => {
                    log::info!("Admin privileges confirmed via net session");
                    true
                }
                _ => {
                    log::debug!("Both fltmc and net session failed, no admin privileges");
                    false
                }
            }
        }
        Err(e) => {
            log::debug!("fltmc error {e}, trying net session as fallback");
            match fallback().await {
                Ok(true) => {
                    log::info!("Admin privileges confirmed via net session");
                    true
                }
                _ => {
                    log::debug!("Both fltmc and net session failed, no admin privileges");
                    false
                }
            }
        }
    };

    if let Ok(mut guard) = ADMIN_PRIVILEGE.lock() {
        *guard = Some(result);
    }
    Ok(result)
}

#[cfg(not(target_os = "windows"))]
pub async fn check_admin_privileges() -> Result<bool, String> {
    Ok(true)
}

/// `getSessionAdminStatus`（同步缓存读取）：非 Windows 永远 true；Windows 返回已缓存的
/// 管理员状态，尚未初始化时回退 false（同 TS 的 `sessionAdminStatus ?? false`）。
///
/// 供 `get_mihomo_ipc_path` 在同步上下文里决定 Windows 命名管道的 `mihomo-admin` vs
/// `mihomo-user` 前缀；缓存由启动流程里的 `init_session_admin_status` 预先填充。
pub fn get_session_admin_status() -> bool {
    #[cfg(target_os = "windows")]
    {
        ADMIN_PRIVILEGE
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

/// `initAdminStatus`：启动时预填充会话管理员状态缓存（对照 TS 的 `initAdminStatus`）。
pub async fn init_session_admin_status() {
    #[cfg(target_os = "windows")]
    {
        if ADMIN_PRIVILEGE.lock().ok().and_then(|g| *g).is_some() {
            return;
        }
        let value = check_admin_privileges().await.unwrap_or(false);
        if let Ok(mut g) = ADMIN_PRIVILEGE.lock() {
            *g = Some(value);
        }
    }
}

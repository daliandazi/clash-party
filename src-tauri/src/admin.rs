//! 管理员权限检测（对照 `src/main/core/admin.ts`）。

use std::sync::Mutex;

#[cfg(target_os = "windows")]
use tokio::process::Command;

/// admin 状态在进程生命周期内不变，永久缓存。
static ADMIN_PRIVILEGE: std::sync::LazyLock<Mutex<Option<bool>>> =
    std::sync::LazyLock::new(|| Mutex::new(None));

/// lifecycle.ts 的同步检测结果直接填入缓存，避免重复跑 fltmc。
pub fn prime_admin_privileges_cache(value: bool) {
    let mut guard = match ADMIN_PRIVILEGE.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        *guard = Some(value);
        log::info!("Admin privileges primed from sync check: {value}");
    }
}

#[cfg(target_os = "windows")]
pub async fn check_admin_privileges() -> Result<bool, String> {
    if let Some(v) = *ADMIN_PRIVILEGE.lock().map_err(|e| e.to_string())? {
        return Ok(v);
    }

    // fltmc，超时 1500ms；失败再用 net session 兜底。
    let fltmc = Command::new("fltmc")
        .output()
        .await
        .map(|o| o.status.success());
    let fallback = || async {
        Command::new("net")
            .args(["session"])
            .output()
            .await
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

//! 系统杂项（阶段 4b）：`openUWPTool` 与 `setupFirewall`（均 Windows-only）。
//!
//! 对照 `src/main/sys/misc.ts`。

#[cfg(target_os = "windows")]
use std::path::PathBuf;
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "windows")]
use tokio::process::Command;

pub async fn open_uwp_tool<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        open_uwp_tool_windows().await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
async fn open_uwp_tool_windows() -> Result<(), String> {
    let uwp = resources_files_dir().join("enableLoopback.exe");

    let is_admin = crate::admin::check_admin_privileges().await?;
    if !is_admin {
        let escaped = uwp.to_string_lossy().replace('\'', "''");
        let command = format!(
            "powershell -NoProfile -Command \"Start-Process -FilePath '{escaped}' -Verb RunAs -Wait\""
        );
        let out = Command::new("cmd")
            .args(["/C", &command])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok(());
    }
    let out = Command::new(&uwp)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn resources_files_dir() -> PathBuf {
    crate::paths::resources_files_dir()
}

pub async fn setup_firewall<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        setup_firewall_windows().await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
async fn setup_firewall_windows() -> Result<(), String> {
    let rules: Vec<(&str, String)> = vec![
        (
            "mihomo",
            crate::paths::core_path("mihomo")
                .to_string_lossy()
                .to_string(),
        ),
        (
            "mihomo-alpha",
            crate::paths::core_path("mihomo-alpha")
                .to_string_lossy()
                .to_string(),
        ),
        (
            "Mihomo Party",
            std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
        ),
    ];

    for (name, program) in rules {
        // delete（不存在则忽略）
        let _ = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                &format!("name={name}"),
            ])
            .output()
            .await;
        let out = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={name}"),
                "dir=in",
                "action=allow",
                &format!("program={program}"),
                "enable=yes",
                "profile=any",
            ])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn open_uwp_tool_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    open_uwp_tool(&app).await
}

#[tauri::command]
pub async fn setup_firewall_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    setup_firewall(&app).await
}

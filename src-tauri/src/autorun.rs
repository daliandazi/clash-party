//! 开机启动（阶段 4b），行为对照 `src/main/sys/autoRun.ts`。
//!
//! - Windows：计划任务 + 注册表兜底
//! - macOS：osascript 的登录项
//! - Linux：`~/.config/autostart/mihomo-party.desktop`

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Runtime};
use tokio::process::Command;

#[cfg(any(target_os = "windows", target_os = "linux"))]
const APP_NAME: &str = "mihomo-party";

/// 当前可执行文件路径，与 `dirs.ts` 的 `exePath()`（`app.getPath('exe')`）一致。
fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// 用户主目录，与 Electron `app.getPath('home')` 一致（仅 Linux 自动启动用到）。
#[cfg(target_os = "linux")]
fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Windows 计划任务 XML，与 `getTaskXml` 一致。
#[cfg(target_os = "windows")]
fn get_task_xml(as_admin: bool) -> String {
    let run_level = if as_admin {
        "HighestAvailable"
    } else {
        "LeastPrivilege"
    };
    // 修复：Command 里的引号数量与 TS 完全一致（TS：`"${exePath()}"` 再外层还有一层引号）。
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>PT3S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>{run_level}</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>3</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{0}"</Command>
    </Exec>
  </Actions>
</Task>
"#,
        exe_path().display()
    )
}

/// macOS 登录项名称：exePath 去掉 `.app` 后缀并去掉 `/Applications/` 前缀。
#[cfg(target_os = "macos")]
fn login_item_name(exe: &Path) -> String {
    let s = exe.to_string_lossy().to_string();
    s.split(".app")
        .next()
        .unwrap_or(&s)
        .replace("/Applications/", "")
}

/// macOS 登录项完整 app 路径：`{exePath().split('.app')[0]}.app`。
#[cfg(target_os = "macos")]
fn login_item_path(exe: &Path) -> String {
    let s = exe.to_string_lossy().to_string();
    let base = s.split(".app").next().unwrap_or(&s);
    format!("{base}.app")
}

#[allow(clippy::needless_return)]
pub async fn check_auto_run<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let _ = app;
    #[cfg(target_os = "windows")]
    {
        return check_auto_run_windows().await;
    }
    #[cfg(target_os = "macos")]
    {
        return check_auto_run_macos().await;
    }
    #[cfg(target_os = "linux")]
    {
        return Ok(check_auto_run_linux());
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(false)
    }
}

#[allow(clippy::needless_return)]
pub async fn enable_auto_run<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let _ = app;
    #[cfg(target_os = "windows")]
    {
        return enable_auto_run_windows().await;
    }
    #[cfg(target_os = "macos")]
    {
        return enable_auto_run_macos().await;
    }
    #[cfg(target_os = "linux")]
    {
        return enable_auto_run_linux().await;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(())
    }
}

#[allow(clippy::needless_return)]
pub async fn disable_auto_run<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let _ = app;
    #[cfg(target_os = "windows")]
    {
        return disable_auto_run_windows().await;
    }
    #[cfg(target_os = "macos")]
    {
        return disable_auto_run_macos().await;
    }
    #[cfg(target_os = "linux")]
    {
        return disable_auto_run_linux().await;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
async fn run_command_output(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        // 用 stdout 优先（部分命令成功也写 stderr）
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if !stdout.is_empty() {
            return Ok(stdout);
        }
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

/// `checkAutoRun` 的 Windows 分支。
#[cfg(target_os = "windows")]
async fn check_auto_run_windows() -> Result<bool, String> {
    // 先检查任务计划程序
    let schtasks = format!(r"%SystemRoot%\System32\schtasks.exe");
    if let Ok(stdout) = run_command_output(
        "cmd",
        &[
            "/C",
            &format!("chcp 437 >nul && {schtasks} /query /tn \"{APP_NAME}\""),
        ],
    )
    .await
        && stdout.contains(APP_NAME)
    {
        return Ok(true);
    }
    // 注册表兜底
    match run_command_output(
        "reg",
        &[
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            APP_NAME,
        ],
    )
    .await
    {
        Ok(stdout) => Ok(stdout.contains(APP_NAME)),
        Err(_) => Ok(false),
    }
}

#[cfg(target_os = "windows")]
async fn enable_auto_run_windows() -> Result<(), String> {
    let reg_path = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let task_file = std::env::temp_dir().join(format!("{APP_NAME}.xml"));
    let is_admin = crate::admin::check_admin_privileges().await?;

    // UTF-16LE with BOM
    let xml = get_task_xml(is_admin);
    let mut utf16: Vec<u8> = Vec::with_capacity(xml.len() * 2 + 2);
    utf16.extend_from_slice(&[0xFF, 0xFE]);
    for u in xml.encode_utf16() {
        utf16.extend_from_slice(&u.to_le_bytes());
    }
    tokio::fs::write(&task_file, utf16)
        .await
        .map_err(|e| e.to_string())?;

    // 先删注册表兜底项（忽略错误）
    let _ = run_command_output("reg", &["delete", reg_path, "/v", APP_NAME, "/f"]).await;

    let mut task_created = false;
    let schtasks = r"%SystemRoot%\System32\schtasks.exe";
    if is_admin {
        match run_command_output(
            "cmd",
            &[
                "/C",
                &format!(
                    "{schtasks} /create /tn \"{APP_NAME}\" /xml \"{}\" /f",
                    task_file.display()
                ),
            ],
        )
        .await
        {
            Ok(_) => task_created = true,
            Err(e) => log::warn!("Failed to create scheduled task as admin: {e}"),
        }
    } else {
        let ps = format!(
            "powershell -NoProfile -Command \"Start-Process schtasks -Verb RunAs -ArgumentList '/create', '/tn', '{APP_NAME}', '/xml', '{}', '/f' -WindowStyle Hidden -Wait\"",
            task_file.display()
        );
        match run_command_output("cmd", &["/C", &ps]).await {
            Ok(_) => {
                tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
            }
            Err(_) => {
                log::info!("Scheduled task creation failed, trying registry fallback");
            }
        }
    }

    if !task_created {
        if let Ok(stdout) = run_command_output(
            "cmd",
            &[
                "/C",
                &format!("chcp 437 >nul && {schtasks} /query /tn \"{APP_NAME}\""),
            ],
        )
        .await
        {
            task_created = stdout.contains(APP_NAME);
            if !task_created {
                log::warn!("Scheduled task creation may have failed or been rejected");
            }
        }
    }

    if !task_created {
        log::info!("Using registry fallback for auto-run");
        let reg_value = format!("\"{}\"", exe_path().display());
        if let Err(e) = run_command_output(
            "reg",
            &[
                "add", reg_path, "/v", APP_NAME, "/t", "REG_SZ", "/d", &reg_value, "/f",
            ],
        )
        .await
        {
            log::error!("Failed to create registry auto-run entry: {e}");
        } else {
            log::info!("Registry auto-run entry created successfully");
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
async fn disable_auto_run_windows() -> Result<(), String> {
    let reg_path = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let schtasks = r"%SystemRoot%\System32\schtasks.exe";
    let is_admin = crate::admin::check_admin_privileges().await?;

    // 删计划任务（不存在则忽略）
    if is_admin {
        let _ = run_command_output(
            "cmd",
            &["/C", &format!("{schtasks} /delete /tn \"{APP_NAME}\" /f")],
        )
        .await;
    } else {
        let ps = format!(
            "powershell -NoProfile -Command \"Start-Process schtasks -Verb RunAs -ArgumentList '/delete', '/tn', '{APP_NAME}', '/f' -WindowStyle Hidden -Wait\""
        );
        let _ = run_command_output("cmd", &["/C", &ps]).await;
    }

    // 删注册表兜底项
    let _ = run_command_output("reg", &["delete", reg_path, "/v", APP_NAME, "/f"]).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// macOS
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
async fn osascript(applet: &str) -> Result<String, String> {
    let out = Command::new("osascript")
        .args(["-e", applet])
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        Err(if err.is_empty() {
            format!("osascript failed with status {}", out.status)
        } else {
            err
        })
    }
}

#[cfg(target_os = "macos")]
async fn check_auto_run_macos() -> Result<bool, String> {
    let stdout =
        osascript("tell application \"System Events\" to get the name of every login item").await?;
    Ok(stdout.contains(&login_item_name(&exe_path())))
}

#[cfg(target_os = "macos")]
async fn enable_auto_run_macos() -> Result<(), String> {
    let app_path = login_item_path(&exe_path());
    // 与 TS 一致：OS 脚本字符串里直接拼接 app 路径（path 由当前 exe 推导，非外部输入）
    let applet = format!(
        "tell application \"System Events\" to make login item at end with properties {{path:\"{app_path}\", hidden:false}}"
    );
    osascript(&applet).await?;
    Ok(())
}

#[cfg(target_os = "macos")]
async fn disable_auto_run_macos() -> Result<(), String> {
    let name = login_item_name(&exe_path());
    let applet = format!("tell application \"System Events\" to delete login item \"{name}\"");
    osascript(&applet).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Linux
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn autostart_dir() -> PathBuf {
    home_dir().join(".config").join("autostart")
}

#[cfg(target_os = "linux")]
fn autostart_file() -> PathBuf {
    autostart_dir().join(format!("{APP_NAME}.desktop"))
}

#[cfg(target_os = "linux")]
fn check_auto_run_linux() -> bool {
    autostart_file().exists()
}

#[cfg(target_os = "linux")]
async fn enable_auto_run_linux() -> Result<(), String> {
    let system_desktop = Path::new("/usr/share/applications").join(format!("{APP_NAME}.desktop"));
    let desktop = if system_desktop.exists() {
        tokio::fs::read_to_string(&system_desktop)
            .await
            .unwrap_or_default()
    } else {
        format!(
            "[Desktop Entry]\nName={APP_NAME}\nExec={} %U\nTerminal=false\nType=Application\nIcon={APP_NAME}\nStartupWMClass={APP_NAME}\nComment=Clash Party\nCategories=Utility;\n",
            exe_path().display()
        )
    };
    tokio::fs::create_dir_all(autostart_dir())
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::write(autostart_file(), desktop)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
async fn disable_auto_run_linux() -> Result<(), String> {
    tokio::fs::remove_file(autostart_file())
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn check_auto_run_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    check_auto_run(&app).await
}

#[tauri::command]
pub async fn enable_auto_run_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    enable_auto_run(&app).await
}

#[tauri::command]
pub async fn disable_auto_run_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    disable_auto_run(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn task_xml_embeds_run_level_and_exe_path() {
        let xml = get_task_xml(true);
        assert!(xml.contains("HighestAvailable"));
        assert!(xml.contains("<Command>"));
        let xml2 = get_task_xml(false);
        assert!(xml2.contains("LeastPrivilege"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn derives_login_item_name_and_path() {
        let p = Path::new("/Applications/mihomo-party.app/Contents/MacOS/mihomo-party");
        assert_eq!(login_item_name(p), "mihomo-party");
        assert_eq!(login_item_path(p), "/Applications/mihomo-party.app");
    }
}

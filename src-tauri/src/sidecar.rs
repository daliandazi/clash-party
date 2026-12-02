use std::process::Stdio;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

static NODE_PORT: Mutex<Option<u16>> = Mutex::new(None);
static NODE_CHILD_PID: Mutex<Option<u32>> = Mutex::new(None);

pub fn get_port() -> Option<u16> {
    NODE_PORT.lock().ok().and_then(|p| *p)
}

fn current_pid() -> Option<u32> {
    NODE_CHILD_PID.lock().ok().and_then(|p| *p)
}

/// Tauri app 退出时调用，向 node-backend 发 SIGTERM 使其做清理（关内核、关系统代理），
/// 最多等待 `timeout`。重启场景下必须等它退出，否则新旧进程会同时操作内核。
pub fn stop_node_backend(timeout: std::time::Duration) {
    let Some(pid) = current_pid() else { return };
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output();
    }
    log::info!("Sent SIGTERM to node-backend PID {}", pid);

    // 子进程退出后 wait 任务会清空 NODE_CHILD_PID
    let deadline = std::time::Instant::now() + timeout;
    while current_pid() == Some(pid) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if current_pid() == Some(pid) {
        log::warn!("node-backend PID {} did not exit within {:?}", pid, timeout);
    }
}

pub async fn start_node_backend(app: &AppHandle) {
    let exe_path = std::env::current_exe().expect("failed to resolve current exe");
    let exe_dir = exe_path.parent().expect("exe has no parent dir");

    // .app bundle 里 exe 在 Contents/MacOS/ 下
    let is_bundled = exe_dir.to_string_lossy().contains(".app/Contents/MacOS");

    let sidecar = if is_bundled {
        exe_dir.join(node_backend_binary_name())
    } else {
        // dev 模式：从项目根目录的构建产物读取
        // exe 在 src-tauri/target/debug/，向上三级到项目根
        let workspace = exe_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .expect("failed to resolve workspace root");
        workspace
            .join("dist/node-backend")
            .join(node_backend_binary_name())
    };

    if !sidecar.exists() {
        log::error!("Node backend binary not found at {:?}", sidecar);
        return;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&sidecar) {
            let mode = meta.permissions().mode();
            if mode & 0o111 == 0 {
                let mut perms = meta.permissions();
                perms.set_mode(mode | 0o755);
                let _ = std::fs::set_permissions(&sidecar, perms);
            }
        }
    }

    let data_dir = app
        .path()
        .app_data_dir()
        .expect("failed to resolve app data dir");

    let port_hint = portpicker::pick_unused_port().unwrap_or(23751);

    log::info!(
        "Starting node backend (hint port {}) from {:?}",
        port_hint,
        sidecar
    );

    // dev 模式: exe 在 src-tauri/target/debug/，上三级到项目根，再加 extra
    // 打包后:   exe 在 Contents/MacOS/，上两级是 Contents，再加 Resources
    let resources_dir = if is_bundled {
        exe_dir
            .parent()
            .map(|p| p.join("Resources"))
            .unwrap_or_else(|| exe_dir.join("Resources"))
    } else {
        let workspace = exe_dir
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| exe_dir.to_path_buf());
        workspace.join("extra")
    };

    let mut child = match Command::new(&sidecar)
        .env("NODE_BACKEND_PORT", port_hint.to_string())
        .env(
            "NODE_BACKEND_DATA_DIR",
            data_dir.to_string_lossy().to_string(),
        )
        .env(
            "NODE_BACKEND_RESOURCES_DIR",
            resources_dir.to_string_lossy().to_string(),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            log::error!("Failed to start node backend: {}", e);
            return;
        }
    };

    // 记录子进程 PID，供退出时发 SIGTERM 清理
    if let (Some(pid), Ok(mut lock)) = (child.id(), NODE_CHILD_PID.lock()) {
        *lock = Some(pid);
    }

    let app_clone = app.clone();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(async move {
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(port_str) = line.strip_prefix("__PORT__=") {
                    if let Ok(port) = port_str.trim().parse::<u16>() {
                        log::info!("Node backend listening on port {}", port);
                        if let Ok(mut lock) = NODE_PORT.lock() {
                            *lock = Some(port);
                        }
                        let _ = app_clone.emit("node-backend-ready", port);
                        if let Some(w) = app_clone.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                } else {
                    log::info!("[node-backend] {}", line);
                }
            }
        });
    }

    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(async move {
            let reader = BufReader::new(stderr);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log::warn!("[node-backend] {}", line);
            }
        });
    }

    tokio::spawn(async move {
        let status = child.wait().await;
        log::error!("Node backend exited: {:?}", status);
        // 子进程退出后清理 pid 记录
        if let Ok(mut lock) = NODE_CHILD_PID.lock() {
            *lock = None;
        }
    });
}

fn node_backend_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "node-backend.exe"
    } else {
        "node-backend"
    }
}

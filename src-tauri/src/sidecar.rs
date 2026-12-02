use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

static NODE_PORT: Mutex<Option<u16>> = Mutex::new(None);
static NODE_CHILD_PID: Mutex<Option<u32>> = Mutex::new(None);
/// bun 编译的 node-backend 另起的事件 WS 端口（`__WS_PORT__=`）；None 表示与 HTTP 同端口。
static NODE_WS_PORT: Mutex<Option<u16>> = Mutex::new(None);

/// 事件 WS 端口：bun 构建单独上报，否则回退到 HTTP 端口。
pub fn get_ws_port() -> Option<u16> {
    NODE_WS_PORT.lock().ok().and_then(|p| *p).or_else(get_port)
}

/// rust-bridge 的端口/token 由 lib.rs 启动后写入，启动 node 时经环境变量传入。
static RUST_BRIDGE_PORT: Mutex<Option<u16>> = Mutex::new(None);
static RUST_BRIDGE_TOKEN: Mutex<Option<String>> = Mutex::new(None);

pub fn set_rust_bridge(port: u16, token: String) {
    if let Ok(mut p) = RUST_BRIDGE_PORT.lock() {
        *p = Some(port);
    }
    if let Ok(mut t) = RUST_BRIDGE_TOKEN.lock() {
        *t = Some(token);
    }
}

fn rust_bridge_port() -> Option<u16> {
    RUST_BRIDGE_PORT.lock().ok().and_then(|p| *p)
}

fn rust_bridge_token() -> Option<String> {
    RUST_BRIDGE_TOKEN.lock().ok().and_then(|t| t.clone())
}
/// 轻量模式标志：node 退出后如果此标志为真，则整个 app 也退出。
static LIGHTWEIGHT_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_lightweight_mode(enabled: bool) {
    LIGHTWEIGHT_MODE.store(enabled, Ordering::Relaxed);
}

fn lightweight_mode() -> bool {
    LIGHTWEIGHT_MODE.load(Ordering::Relaxed)
}

pub fn get_port() -> Option<u16> {
    NODE_PORT.lock().ok().and_then(|p| *p)
}

fn current_pid() -> Option<u32> {
    NODE_CHILD_PID.lock().ok().and_then(|p| *p)
}

/// node-backend 子进程 PID（供 mihomo_api 计算内核 IPC 路径；内核由 node 的 manager
/// 以 `process.pid` 拼进 socket/pipe 名，Rust 侧必须用同一个 pid）。
pub fn get_node_pid() -> Option<u32> {
    current_pid()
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

    let mut cmd = Command::new(&sidecar);
    cmd.env("NODE_BACKEND_PORT", port_hint.to_string())
        .env(
            "NODE_BACKEND_DATA_DIR",
            data_dir.to_string_lossy().to_string(),
        )
        .env(
            "NODE_BACKEND_RESOURCES_DIR",
            resources_dir.to_string_lossy().to_string(),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // rust-bridge 反向通道（阶段 4）：Rust 实现系统代理/PAC，node 内部调用经此回调。
    if let (Some(bp), Some(bt)) = (rust_bridge_port(), rust_bridge_token()) {
        cmd.env("RUST_BRIDGE_PORT", bp.to_string())
            .env("RUST_BRIDGE_TOKEN", bt);
    }

    let mut child = match cmd.spawn() {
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
    let lightweight_app = app.clone();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(async move {
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                // __WS_PORT__ 先于 __PORT__ 输出，前端拿到 HTTP 端口时 WS 端口已就绪
                if let Some(port_str) = line.strip_prefix("__WS_PORT__=") {
                    if let (Ok(port), Ok(mut lock)) =
                        (port_str.trim().parse::<u16>(), NODE_WS_PORT.lock())
                    {
                        log::info!("Node backend event ws on port {}", port);
                        *lock = Some(port);
                    }
                } else if let Some(port_str) = line.strip_prefix("__PORT__=") {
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
        // 轻量模式：node 启动独立内核后自行退出，Rust 也应退出。
        if lightweight_mode() {
            log::info!("Lightweight mode: node backend exited, quitting app");
            lightweight_app.exit(0);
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

//! 内核进程管理，语义对照 `src/main/core/manager.ts`（L2 part A）。
//!
//! Rust 现在自己启动/停止 mihomo 内核（替换 node-backend 的 startup.ts startCoreForStartup
//! 与 entry.ts stopCoreForExit）。内核进程、就绪等待、pid 文件、自动重启、端口回退、
//! 轻量模式、DNS（setPublicDNS / recoverDNS）与系统代理（`sysproxy`）都在这里或由 Rust 承担。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::paths;

const CORE_HOOK_TIMEOUT: Duration = Duration::from_secs(30);
const AUTOMATIC_RESTART_DELAY: Duration = Duration::from_millis(750);
/// 旧内核收到 SIGINT 后的退出宽限（拆 TUN 网卡 / 路由通常 < 1 秒）。
const OLD_CORE_EXIT_GRACE: Duration = Duration::from_secs(5);
const CORE_PROCESS_NAMES: [&str; 3] = ["mihomo", "mihomo-alpha", "mihomo-smart"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Initializing,
    Ready,
    Blocked,
    ShuttingDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupMode {
    Log,
    PostUp,
}

struct ManagerState {
    child_pid: Option<u32>,
    phase: Phase,
    restarting: bool,
    cancel_startup: Option<Arc<tokio::sync::Notify>>,
    /// 内核 API 就绪的时间戳（`complete_core_startup` 记录，用于 uptime）。
    ready_at: Option<std::time::Instant>,
}

impl ManagerState {
    fn new() -> Self {
        ManagerState {
            child_pid: None,
            phase: Phase::Ready,
            restarting: false,
            cancel_startup: None,
            ready_at: None,
        }
    }
}

static STATE: std::sync::LazyLock<Mutex<ManagerState>> =
    std::sync::LazyLock::new(|| Mutex::new(ManagerState::new()));

/// 串行化核心操作（prepare/spawn 互斥）。用 `Semaphore` 许可当守卫（OwnedPermit 是 Send），
/// 跨 await 持许可时 future 仍可 Send。
static OP_QUEUE: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)));

fn phase() -> Phase {
    STATE.lock().ok().map(|s| s.phase).unwrap_or(Phase::Ready)
}

fn set_phase(p: Phase) {
    if let Ok(mut s) = STATE.lock() {
        s.phase = p;
    }
}

fn clear_core_ready() {
    if let Ok(mut s) = STATE.lock() {
        s.ready_at = None;
    }
}

fn set_child_pid(pid: Option<u32>) {
    if let Ok(mut s) = STATE.lock() {
        s.child_pid = pid;
    }
}

/// `hasCoreProcess`：child 存在且未退出。
pub fn has_core_process() -> bool {
    STATE
        .lock()
        .ok()
        .map(|s| s.child_pid.is_some())
        .unwrap_or(false)
}

fn ensure_core_operation_allowed() -> Result<(), String> {
    match phase() {
        Phase::Initializing => Err("Core is still initializing".into()),
        Phase::Blocked => {
            Err("Core startup is unavailable because startup safety checks did not pass".into())
        }
        Phase::ShuttingDown => {
            Err("Core startup was cancelled because the application is shutting down".into())
        }
        Phase::Ready => Ok(()),
    }
}

fn ensure_not_shutting_down() -> Result<(), String> {
    if phase() == Phase::ShuttingDown {
        Err("Core startup was cancelled because the application is shutting down".into())
    } else {
        Ok(())
    }
}

fn is_restarting() -> bool {
    STATE.lock().ok().map(|s| s.restarting).unwrap_or(false)
}

/// 子进程退出后是否触发非预期退出自动重启：仅当阶段为 Ready 且不在重启中。
/// 用户主动 `restartCore` 会把 `restarting` 置为 true，从而避免一次重启触发两次启动。
fn should_auto_restart(phase: Phase, restarting: bool) -> bool {
    phase == Phase::Ready && !restarting
}

/// 内核启动后不到这么久就退出，算一次「快速退出」。
const FAST_EXIT_SECS: u64 = 10;

/// 内核代数：每次启动 +1。退出监听只在「自己这一代还是最新」时才自动重启，
/// 避免旧内核的退出通知在新内核已经起来之后才到、又把新内核停掉（重启风暴的来源）。
static CORE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_core_generation() -> u64 {
    CORE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

fn current_core_generation() -> u64 {
    CORE_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// 这次退出是否还需要自动重启：必须是本次启动的那一代，且没有更新的内核已启动。
pub fn should_restart_on_exit(my_generation: u64, latest_generation: u64) -> bool {
    my_generation == latest_generation
}

/// 连续快速退出的次数（超过 FAST_EXIT_SECS 正常运行时清零）。
static FAST_EXITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 记一次内核退出，返回连续快速退出的次数。跑够久就清零。
async fn record_core_exit(uptime: Option<u64>) -> u32 {
    use std::sync::atomic::Ordering;
    if uptime.is_none_or(|s| s >= FAST_EXIT_SECS) {
        FAST_EXITS.store(0, Ordering::Relaxed);
        return 0;
    }
    FAST_EXITS.fetch_add(1, Ordering::Relaxed) + 1
}

/// 连续快速退出这么多次后不再自动重启，避免无限循环空转（用户可手动重启内核）。
const MAX_FAST_EXITS: u32 = 8;

/// 自动重启前的等待：首次 300ms，之后 300ms 起翻倍，最多 30 秒。
pub fn restart_backoff(consecutive_fast_exits: u32) -> Duration {
    if consecutive_fast_exits <= 1 {
        return Duration::from_millis(300);
    }
    let exp = (consecutive_fast_exits - 1).min(7);
    let ms = 300u64.saturating_mul(1u64 << exp).min(30_000);
    Duration::from_millis(ms)
}

fn set_restarting(v: bool) {
    if let Ok(mut s) = STATE.lock() {
        s.restarting = v;
    }
}

fn cancel_active_startup() {
    if let Ok(mut s) = STATE.lock()
        && let Some(c) = s.cancel_startup.take()
    {
        c.notify_waiters();
    }
}

fn set_cancel_startup(n: Option<Arc<tokio::sync::Notify>>) {
    if let Ok(mut s) = STATE.lock() {
        s.cancel_startup = n;
    }
}

/// 记录内核就绪时间（API 就绪时调用）。
fn mark_core_ready() {
    if let Ok(mut s) = STATE.lock() {
        s.ready_at = Some(std::time::Instant::now());
    }
}

/// 内核就绪后的秒数（未就绪返回 None）。纯计算逻辑便于测试。
pub fn uptime_secs_since(ready_at: Option<std::time::Instant>) -> Option<u64> {
    ready_at.map(|t| t.elapsed().as_secs())
}

/// `core_uptime_secs`：内核就绪后的秒数。
pub fn core_uptime_secs() -> Option<u64> {
    let ready_at = STATE.lock().ok().and_then(|s| s.ready_at);
    uptime_secs_since(ready_at)
}

/// 同步强杀内核（退出兜底用，不依赖异步运行时）：子进程和 pid 文件里的内核都杀掉。
pub fn kill_core_now() {
    #[cfg(unix)]
    {
        let mut pids: Vec<u32> = current_child_pid().into_iter().collect();
        if let Some(app) = crate::events::latest_app_handle()
            && let Ok(dir) = paths::data_dir(&app)
            && let Ok(s) = std::fs::read_to_string(core_pid_path(&dir))
            && let Ok(pid) = s.trim().parse::<u32>()
            && pid > 0
            && !pids.contains(&pid)
        {
            pids.push(pid);
        }
        for pid in pids {
            // SAFETY: 只向内核进程 pid 发信号；进程已不存在时 kill 返回错误，无副作用
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }
}

fn current_child_pid() -> Option<u32> {
    STATE.lock().ok().and_then(|s| s.child_pid)
}

// ---------------------------------------------------------------------------
// 环境变量 / hook
// ---------------------------------------------------------------------------

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn hook_touch_command(file: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("type nul > {file}")
    } else {
        format!(": > {}", shell_quote(file))
    }
}

fn core_hook_dir(data_dir: &Path) -> PathBuf {
    if cfg!(target_os = "windows")
        && let Ok(program_data) = std::env::var("ProgramData")
    {
        return Path::new(&program_data)
            .join("mihomo-party")
            .join("core-hooks");
    }
    data_dir.join("core-hooks")
}

struct StartupHook {
    hook_dir: PathBuf,
    up_file: PathBuf,
    up_file_name: String,
    post_up_command: String,
    #[allow(dead_code)]
    post_down_command: String,
}

async fn create_core_startup_hook(data_dir: &Path) -> Result<StartupHook, String> {
    let run_id = random_hex();
    let hook_dir = core_hook_dir(data_dir);
    let _ = tokio::fs::remove_dir_all(&hook_dir).await;
    tokio::fs::create_dir_all(&hook_dir)
        .await
        .map_err(|e| e.to_string())?;

    let up_file_name = format!("{run_id}.up");
    let down_file_name = format!("{run_id}.down");
    let up_file = hook_dir.join(&up_file_name);
    let down_file = hook_dir.join(&down_file_name);
    Ok(StartupHook {
        hook_dir,
        post_up_command: hook_touch_command(&up_file.to_string_lossy()),
        post_down_command: hook_touch_command(&down_file.to_string_lossy()),
        up_file,
        up_file_name,
    })
}

fn random_hex() -> String {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        buf.iter_mut()
            .enumerate()
            .for_each(|(i, b)| *b = (nanos >> (i * 8)) as u8);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn build_core_env(safe_path: Option<&Path>, age_secret_key: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    let normalized = crate::age::parse_age_secret_keys(age_secret_key).join("\n");
    if !normalized.is_empty() {
        env.push(("CLASH_AGE_SECRET_KEY".to_string(), normalized));
    }
    if let Some(safe_path) = safe_path {
        let new_path = safe_path.to_string_lossy().to_string();
        let existing = std::env::var("SAFE_PATHS").unwrap_or_default();
        env.push((
            "SAFE_PATHS".to_string(),
            append_safe_path(&existing, &new_path, cfg!(target_os = "windows")),
        ));
    }
    env
}

// ---------------------------------------------------------------------------
// pid 文件
// ---------------------------------------------------------------------------

fn core_pid_path(data_dir: &Path) -> PathBuf {
    data_dir.join("core.pid")
}

async fn write_core_pid_file(data_dir: &Path, pid: Option<u32>) {
    let Some(pid) = pid else { return };
    let _ =
        crate::fsutil::atomic_write_async(core_pid_path(data_dir), pid.to_string().into_bytes())
            .await;
}

/// pid 文件里的进程是否该被这次停止操作杀掉。
///
/// `stopped_pid` 是本次实际停掉的内核。文件里如果已经是另一个 pid（并发的重启刚写进去的
/// 新内核），就不能杀，否则两个重启路径会互相打断，陷入无限重启。
pub fn should_kill_pid_file_core(file_pid: u32, stopped_pid: Option<u32>, alive: bool) -> bool {
    alive && (file_pid == 0 || stopped_pid.is_none_or(|p| p == file_pid))
}

async fn stop_pid_file_core(data_dir: &Path, stopped_pid: Option<u32>) {
    let pid_path = core_pid_path(data_dir);
    if !pid_path.exists() {
        return;
    }
    let content = tokio::fs::read_to_string(&pid_path)
        .await
        .unwrap_or_default();
    let pid: i64 = content.trim().parse().unwrap_or(0);
    if pid > 0 {
        let alive = process_alive(pid as u32).await;
        if !should_kill_pid_file_core(pid as u32, stopped_pid, alive) {
            log::info!("PID {pid} in pid file is a newer core, leaving it alone");
            return;
        }
        let owned =
            crate::core_process::verify_process_owner(pid as u32, &CORE_PROCESS_NAMES).await;
        if owned {
            send_signal(pid as u32, Signal::Int).await;
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            let mut still_running = true;
            while still_running && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
                still_running = process_alive(pid as u32).await;
            }
            if still_running {
                send_signal(pid as u32, Signal::Kill).await;
            }
        } else {
            log::info!("PID {pid} is not a known mihomo process, skipping kill");
        }
    }
    let _ = tokio::fs::remove_file(&pid_path).await;
}

#[derive(Clone, Copy)]
enum Signal {
    Int,
    Kill,
}

async fn send_signal(pid: u32, sig: Signal) {
    #[cfg(unix)]
    {
        let s = match sig {
            Signal::Int => libc::SIGINT,
            Signal::Kill => libc::SIGKILL,
        };
        unsafe {
            libc::kill(pid as libc::pid_t, s);
        }
    }
    #[cfg(windows)]
    {
        let _ = tokio::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output()
            .await;
        let _ = sig;
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, sig);
    }
}

/// 等进程退出：先等 `grace`，还在就 SIGKILL 再等 1 秒。
async fn wait_process_exit(pid: u32, grace: Duration) {
    let deadline = std::time::Instant::now() + grace;
    while process_alive(pid).await {
        if std::time::Instant::now() >= deadline {
            log::warn!("Core {pid} did not exit within {grace:?}, sending SIGKILL");
            send_signal(pid, Signal::Kill).await;
            let kill_deadline = std::time::Instant::now() + Duration::from_secs(1);
            while process_alive(pid).await && std::time::Instant::now() < kill_deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        crate::core_process::pid_exists(pid)
    }
    #[cfg(windows)]
    {
        let out = tokio::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .await;
        out.map(|o| !o.stdout.is_empty()).unwrap_or(false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

// ---------------------------------------------------------------------------
// 端口回退
// ---------------------------------------------------------------------------

async fn reassign_occupied_ports(
    app: &tauri::AppHandle,
    data_dir: &Path,
    mihomo_config: &Value,
) -> Result<(), String> {
    if has_core_process() || core_pid_path(data_dir).exists() {
        return Ok(());
    }
    let ports = crate::port_fallback::extract_ports(mihomo_config);
    let changes = crate::port_fallback::plan_port_reassignment(
        &ports,
        |p| Box::pin(crate::port_fallback::is_port_free(p, "127.0.0.1")),
        200,
    )
    .await?;
    if changes.is_empty() {
        return Ok(());
    }
    for c in &changes {
        log::warn!(
            "{} {} is in use by another program, switching to {}",
            c.field,
            c.from,
            c.to
        );
    }
    let patch = serde_json::Map::from_iter(
        changes
            .iter()
            .map(|c| (c.field.to_string(), Value::from(c.to))),
    );
    crate::config::mihomo::set_controled_mihomo_ports_impl(app, Value::Object(patch)).await?;
    crate::events::notify(app, "controledMihomoConfigUpdated");
    Ok(())
}

// ---------------------------------------------------------------------------
// 核心配置
// ---------------------------------------------------------------------------

struct CoreConfig {
    core_path: PathBuf,
    work_dir: PathBuf,
    safe_path: Option<PathBuf>,
    ipc_path: String,
    log_level: String,
    tun_enabled: bool,
    #[allow(dead_code)]
    auto_set_dns: bool,
    #[allow(dead_code)]
    cpu_priority: String,
    age_secret_key: String,
    detached: bool,
    startup_mode: StartupMode,
    startup_hook: Option<StartupHook>,
}

#[derive(Default)]
struct PrepareOptions {
    defer_runtime_switch: bool,
}

fn read_language(data_dir: &Path) -> String {
    let path = data_dir.join("config.yaml");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| {
            let v = crate::yaml::parse(&s);
            v.get("language")
                .and_then(|l| l.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "zh-CN".to_string())
}

pub async fn check_profile_config(
    data_dir: &Path,
    config_path: &Path,
    core: &str,
    age_secret_key: &str,
) -> Result<(), String> {
    let core_path = paths::core_path(core);
    let test_dir = paths::test_dir(data_dir);
    let normalized = crate::age::parse_age_secret_keys(age_secret_key).join("\n");

    let mut cmd = tokio::process::Command::new(&core_path);
    cmd.arg("-t")
        .arg("-f")
        .arg(config_path)
        .arg("-d")
        .arg(&test_dir);
    if !normalized.is_empty() {
        cmd.env("CLASH_AGE_SECRET_KEY", &normalized);
    }

    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to spawn core check: {e}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    log::error!("Profile check failed: {stderr}");

    let error_lines: Vec<String> = stdout
        .lines()
        .filter(|l| l.contains("level=error") || l.contains("error"))
        .map(|l| {
            if l.contains("level=error") {
                l.split("level=error")
                    .nth(1)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(l)
                    .to_string()
            } else {
                l.trim().to_string()
            }
        })
        .filter(|l| !l.is_empty())
        .collect();

    let lang = read_language(data_dir);
    let label = crate::i18n::t(&lang, "mihomo.error.profileCheckFailed");
    if error_lines.is_empty() {
        let all_lines: Vec<String> = stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .collect();
        Err(format!("{label}:\n{}", all_lines.join("\n")))
    } else {
        Err(format!("{label}:\n{}", error_lines.join("\n")))
    }
}

async fn prepare_core_runtime(
    app: &tauri::AppHandle,
    data_dir: &Path,
    config: &CoreConfig,
) -> Result<(), String> {
    crate::core_process::cleanup_socket_file(data_dir).await;

    if config.tun_enabled && config.auto_set_dns {
        ensure_not_shutting_down()?;
        // setPublicDNS 已迁到 Rust
        let _ = crate::dns::set_public_dns(app.clone()).await;
        ensure_not_shutting_down()?;
    }
    Ok(())
}

async fn prepare_core(
    app: &tauri::AppHandle,
    detached: bool,
    skip_stop: bool,
    options: &PrepareOptions,
) -> Result<CoreConfig, String> {
    let data_dir = paths::data_dir(app)?;
    ensure_runtime_files(&data_dir).await?;

    let (app_config, mihomo_config) = tokio::try_join!(
        crate::config::app::get_app_config_impl(app, false),
        crate::config::mihomo::get_controled_mihomo_config_impl(app, false),
    )?;

    let mut core = app_config
        .get("core")
        .and_then(|v| v.as_str())
        .unwrap_or("mihomo")
        .to_string();

    // Smart 内核不随安装包分发，首次使用时下载。
    // 失败时切回标准内核：运行中切换（重启）报错并保留旧内核；启动时直接用标准内核起，避免没有代理可用。
    if paths::DOWNLOADED_CORES.contains(&core.as_str())
        && !paths::core_path(&core).exists()
        && let Err(e) = crate::github::download_smart_core().await
    {
        log::error!("Smart core download failed: {e}");
        crate::config::app::patch_app_config_impl(
            app,
            serde_json::json!({ "core": "mihomo", "enableSmartCore": false }),
        )
        .await?;
        crate::events::emit_config_event(app.clone(), "appConfigUpdated".into());
        if has_core_process() {
            return Err(format!("Smart 内核下载失败，已切回 mihomo 内核：{e}"));
        }
        core = "mihomo".to_string();
    }
    let auto_set_dns = app_config
        .get("autoSetDNS")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let diff_work_dir = app_config
        .get("diffWorkDir")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let _cpu_priority = app_config
        .get("mihomoCpuPriority")
        .and_then(|v| v.as_str())
        .unwrap_or("PRIORITY_NORMAL")
        .to_string();
    let startup_mode_raw = app_config
        .get("coreStartupMode")
        .and_then(|v| v.as_str())
        .unwrap_or("log")
        .to_string();

    // 内核日志大小上限（与 logFile.ts 的 setGlobalMaxLogFileSizeMB 一致）
    if let Some(mb) = app_config.get("maxLogFileSize").and_then(|v| v.as_f64()) {
        crate::core_log::set_global_max_log_file_size_mb(mb);
    }

    let test_profile_on_start = app_config
        .get("testProfileOnStart")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let log_level = mihomo_config
        .get("log-level")
        .and_then(|v| v.as_str())
        .unwrap_or("info")
        .to_string();
    let tun_enabled = mihomo_config
        .get("tun")
        .and_then(|t| t.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    crate::config::smart_override::manage_smart_override_impl(app).await?;

    reassign_occupied_ports(app, &data_dir, &mihomo_config).await?;

    let current = crate::factory::generate_profile_impl(app, None, Default::default()).await?;
    let profile_item = match current.as_deref() {
        Some(id) => {
            crate::config::profile::get_profile_item_impl(app, Some(id.to_string())).await?
        }
        None => Value::Null,
    };
    let age_secret_key = profile_item
        .get("ageSecretKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if test_profile_on_start {
        let config_path = work_config_path(&data_dir, diff_work_dir, current.as_deref());
        check_profile_config(&data_dir, &config_path, &core, &age_secret_key).await?;
    }

    // 每次启动内核换新的 socket 文件名（见 core_process::next_ipc_generation）
    let previous_ipc = crate::core_process::get_mihomo_ipc_path();
    crate::core_process::next_ipc_generation();
    let ipc_path = crate::core_process::get_mihomo_ipc_path();
    if previous_ipc != ipc_path {
        // 旧文件能删就删（root 拥有的删不掉，留在 /tmp 不影响，重启电脑会清空）
        let _ = std::fs::remove_file(&previous_ipc);
    }
    log::info!("Using IPC path: {ipc_path}");

    if cfg!(target_os = "windows") {
        crate::core_process::validate_windows_pipe_access(&ipc_path).await;
    }

    let startup_mode = if startup_mode_raw == "post-up" {
        StartupMode::PostUp
    } else {
        StartupMode::Log
    };
    let startup_hook = if !detached && startup_mode == StartupMode::PostUp {
        Some(create_core_startup_hook(&data_dir).await?)
    } else {
        None
    };

    let config = CoreConfig {
        core_path: paths::core_path(&core),
        work_dir: work_dir(&data_dir, diff_work_dir, current.as_deref()),
        safe_path: if diff_work_dir {
            Some(data_dir.join("work"))
        } else {
            None
        },
        ipc_path,
        log_level,
        tun_enabled,
        auto_set_dns,
        cpu_priority: _cpu_priority,
        age_secret_key,
        detached,
        startup_mode,
        startup_hook,
    };

    if !options.defer_runtime_switch {
        if !skip_stop && has_core_process() {
            stop_core_internal(app, &data_dir, false).await?;
        } else {
            stop_pid_file_core(&data_dir, None).await;
        }
        prepare_core_runtime(app, &data_dir, &config).await?;
    }

    Ok(config)
}

fn work_config_path(data_dir: &Path, diff_work_dir: bool, current: Option<&str>) -> PathBuf {
    if diff_work_dir {
        data_dir
            .join("work")
            .join(current.unwrap_or("default"))
            .join("config.yaml")
    } else {
        data_dir.join("work").join("config.yaml")
    }
}

fn work_dir(data_dir: &Path, diff_work_dir: bool, current: Option<&str>) -> PathBuf {
    if diff_work_dir {
        data_dir.join("work").join(current.unwrap_or("default"))
    } else {
        data_dir.join("work")
    }
}

// ---------------------------------------------------------------------------
// 运行时文件（ensureRuntimeFiles 的 initFiles 等价物）
// ---------------------------------------------------------------------------

async fn ensure_runtime_files(data_dir: &Path) -> Result<(), String> {
    let work_dir = data_dir.join("work");
    let test_dir = data_dir.join("test");
    tokio::fs::create_dir_all(&work_dir)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::create_dir_all(&test_dir)
        .await
        .map_err(|e| e.to_string())?;

    let files = [
        "country.mmdb",
        "geoip.metadb",
        "geoip.dat",
        "geosite.dat",
        "ASN.mmdb",
        "BundleMRS.7z",
    ];
    let critical = ["country.mmdb", "geoip.dat", "geosite.dat"];

    for file in files {
        let source = crate::paths::resources_files_dir().join(file);
        if !source.exists() {
            continue;
        }
        for target_dir in [&work_dir, &test_dir] {
            let target = target_dir.join(file);
            let should_copy =
                !target.exists() || source_newer(&source, &target).await.unwrap_or(true);
            if !should_copy {
                continue;
            }
            let copy = {
                let source = source.clone();
                let target = target.clone();
                tokio::task::spawn_blocking(move || std::fs::copy(&source, &target))
                    .await
                    .map_err(|e| e.to_string())?
            };
            if let Err(e) = copy {
                if critical.contains(&file) {
                    return Err(format!("Failed to copy critical file {file}: {e}"));
                }
                log::warn!("Failed to copy {file}: {e}");
            }
        }
    }
    Ok(())
}

async fn source_newer(source: &Path, target: &Path) -> Result<bool, String> {
    let s = tokio::fs::metadata(source)
        .await
        .map_err(|e| e.to_string())?;
    let t = tokio::fs::metadata(target)
        .await
        .map_err(|e| e.to_string())?;
    let sm = s.modified().map_err(|e| e.to_string())?;
    let tm = t.modified().map_err(|e| e.to_string())?;
    Ok(sm > tm)
}

// ---------------------------------------------------------------------------
// spawn
// ---------------------------------------------------------------------------

fn spawn_core_process(config: &CoreConfig) -> Result<tokio::process::Child, String> {
    let ctl_param = if cfg!(target_os = "windows") {
        "-ext-ctl-pipe"
    } else {
        "-ext-ctl-unix"
    };

    let mut cmd = tokio::process::Command::new(&config.core_path);
    cmd.arg("-d")
        .arg(&config.work_dir)
        .arg(ctl_param)
        .arg(&config.ipc_path);

    if let Some(hook) = &config.startup_hook {
        cmd.arg("-post-up")
            .arg(&hook.post_up_command)
            .arg("-post-down")
            .arg(&hook.post_down_command);
        log::info!(
            "Core startup mode: post-up, post-up command: {}",
            hook.post_up_command
        );
    } else if !config.detached {
        log::info!("Core startup mode: {:?}", config.startup_mode);
    }

    for (k, v) in build_core_env(config.safe_path.as_deref(), &config.age_secret_key) {
        cmd.env(k, v);
    }
    cmd.stdin(std::process::Stdio::null());
    if config.detached {
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
    } else {
        cmd.stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
    }

    cmd.spawn()
        .map_err(|e| format!("Failed to spawn core: {e}"))
}

// ---------------------------------------------------------------------------
// 就绪等待
// ---------------------------------------------------------------------------

/// 启动等待句柄：oneshot 在「API 就绪」时 resolve。
fn log_file_path(data_dir: &Path) -> PathBuf {
    crate::core_log::core_log_path(data_dir)
}

/// 只把流内容写入日志文件（不驱动就绪），用于 stderr 与 post-up 模式的 stdout。
async fn pump_log_only<R>(stream: R, log_file: PathBuf)
where
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        if !line.is_empty() {
            crate::core_log::append_core_log(log_file.clone(), line.as_bytes()).await;
        }
    }
}

/// 从 stdout 读行：写日志 + 驱动就绪/错误检测。
async fn pump_stdout(
    stream: tokio::process::ChildStdout,
    log_file: PathBuf,
    app: tauri::AppHandle,
    data_dir: PathBuf,
    mode: StartupMode,
    log_level: String,
    ready: tokio::sync::oneshot::Sender<Result<(), String>>,
) {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut ready = Some(ready);
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        if !line.is_empty() {
            crate::core_log::append_core_log(log_file.clone(), line.as_bytes()).await;
        }
        let signal = detect_stdout(&app, &data_dir, mode, &line).await;
        match signal {
            StdoutSignal::ApiReady => {
                if let Some(r) = ready.take() {
                    complete_core_startup(&app, &log_level);
                    start_api_streams().await;
                    let _ = r.send(Ok(()));
                }
            }
            StdoutSignal::Reject(err) => {
                if let Some(r) = ready.take() {
                    let _ = r.send(Err(err));
                }
            }
            StdoutSignal::None => {}
        }
    }
    // 提前退出：通知错误
    if let Some(r) = ready.take() {
        let _ = r.send(Err("Core exited before startup completed".into()));
    }
}

enum StdoutSignal {
    None,
    ApiReady,
    Reject(String),
}

/// 就绪信号分类的纯逻辑（无副作用，便于测试）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StdoutSignalKind {
    None,
    TunPermissionDenied,
    ControllerListenError,
    ApiReady,
}

fn classify_stdout_line(line: &str, mode: StartupMode) -> StdoutSignalKind {
    // TUN 权限错误：不同内核版本大小写不同（`Connect: operation not permitted` /
    // `operation not permitted`），统一转小写匹配
    let lower = line.to_ascii_lowercase();
    if lower.contains("configure tun interface") && lower.contains("operation not permitted") {
        return StdoutSignalKind::TunPermissionDenied;
    }

    // 控制器监听错误
    let is_controller_error = if cfg!(target_os = "windows") {
        line.contains("External controller pipe listen error")
    } else {
        line.contains("External controller unix listen error")
    };
    if is_controller_error {
        return StdoutSignalKind::ControllerListenError;
    }

    if mode == StartupMode::PostUp {
        return StdoutSignalKind::None;
    }

    let is_api_ready = if cfg!(target_os = "windows") {
        line.contains("RESTful API pipe listening at")
    } else {
        line.contains("RESTful API unix listening at")
    };
    if is_api_ready {
        StdoutSignalKind::ApiReady
    } else {
        StdoutSignalKind::None
    }
}

async fn detect_stdout(
    app: &tauri::AppHandle,
    data_dir: &Path,
    mode: StartupMode,
    line: &str,
) -> StdoutSignal {
    match classify_stdout_line(line, mode) {
        StdoutSignalKind::TunPermissionDenied => {
            let app = app.clone();
            let data_dir = data_dir.to_path_buf();
            let lang = read_language(&data_dir);
            let msg = crate::i18n::t(&lang, "tun.error.tunPermissionDenied");
            // 禁 TUN 并刷新：走轻量直写（不走 patchControledMihomoConfig 的 重启/热更新 路径，
            // 避免类型递归）。内核此时仍在运行，热更新 PATCH 由后台直接发起。
            tauri::async_runtime::spawn(async move {
                disable_tun_quiet(&app).await;
                crate::events::notify(&app, "controledMihomoConfigUpdated");
            });
            StdoutSignal::Reject(msg)
        }
        StdoutSignalKind::ControllerListenError => {
            log::error!("External controller listen error detected: {line}");
            let lang = read_language(data_dir);
            StdoutSignal::Reject(crate::i18n::t(
                &lang,
                "mihomo.error.externalControllerListenError",
            ))
        }
        StdoutSignalKind::ApiReady => StdoutSignal::ApiReady,
        StdoutSignalKind::None => StdoutSignal::None,
    }
}

/// 轻量禁 TUN：直接改 mihomo.yaml + 热 PATCH，不触发 restartCore（避免类型递归）。
async fn disable_tun_quiet(app: &tauri::AppHandle) {
    let Ok(dir) = crate::paths::data_dir(app) else {
        return;
    };
    let path = dir.join("mihomo.yaml");
    let Ok(mut config) = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await
    else {
        return;
    };
    if let Some(tun) = config.get_mut("tun").and_then(|t| t.as_object_mut()) {
        tun.insert("enable".to_string(), Value::Bool(false));
    }
    let _ = crate::config::store_and_write(crate::config::mihomo_store(), &path, config).await;
}

async fn start_api_streams() {
    crate::core_process::wait_for_core_ready().await;
    crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Traffic).await;
    crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Connections).await;
    crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Logs).await;
    crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Memory).await;
}

fn complete_core_startup(app: &tauri::AppHandle, log_level: &str) {
    mark_core_ready();
    // 内核就绪：托盘从启动时的出错表情换成真实状态
    crate::tray::refresh_tray_icon(app);
    crate::events::notify(app, "groupsUpdated");
    crate::events::notify(app, "rulesUpdated");
    // 运行时配置同步到 Gist（已迁到 Rust），并 patch log-level（对照 TS）。
    let app = app.clone();
    let log_level = log_level.to_string();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::gist::upload_runtime_config_if_changed(&app).await {
            log::warn!("[Manager] Failed to sync runtime config to Gist: {e}");
        }
        let _ = crate::mihomo_api::patch_mihomo_config(json!({ "log-level": log_level })).await;
        // 异步验证 mixed-port 是否绑定成功，不阻塞启动流程（旧进程退出后的 TIME_WAIT
        // 可能让新进程核在 mixed-port 上绑定到 0）。
        if let Err(e) = verify_port_binding(&app).await {
            log::warn!("Port binding verification failed: {e}");
        }
    });
}

/// TUN 是否需要修复：配置里开着，内核报告没开，**并且** utun 网卡确实不存在。
/// 两个条件都满足才算坏（2026-12-04 实测：只看一个条件会在 TUN 正常时误判）。
pub fn tun_needs_repair(wanted: bool, runtime_enabled: bool, device_present: Option<bool>) -> bool {
    wanted && !runtime_enabled && device_present == Some(false)
}

/// 网卡是否存在：用 if_nametoindex 按名字查，不依赖网卡上有没有地址。
fn interface_exists(name: &str) -> bool {
    #[cfg(unix)]
    {
        let Ok(c) = std::ffi::CString::new(name) else {
            return false;
        };
        // SAFETY: c 是以 NUL 结尾的有效 C 字符串，if_nametoindex 只读取它
        unsafe { libc::if_nametoindex(c.as_ptr()) != 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = name;
        true
    }
}

/// 上次因 TUN 失效而重启内核的时间（防止反复重启）。
static LAST_TUN_REPAIR: Mutex<Option<std::time::Instant>> = Mutex::new(None);
const TUN_REPAIR_COOLDOWN: Duration = Duration::from_secs(300);

/// 配置开了 TUN 时，确认内核里的 TUN 真的在工作；坏了就重启内核（5 分钟内最多一次）。
///
/// 不用热更新 `PATCH /configs {tun}` 修：mihomo-smart 上热开 TUN 会报
/// `missing interface address`，反而把好好的 TUN 关掉（2026-12-04 实测）。
/// 重启内核会按完整配置重建 TUN。返回 true 表示 TUN 正常（或没开）。
pub async fn ensure_tun_healthy(app: &tauri::AppHandle) -> bool {
    if is_restarting() || !has_core_process() {
        return true;
    }
    let Ok(controlled) = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await
    else {
        return true;
    };
    let tun = controlled.get("tun").cloned().unwrap_or(Value::Null);
    let wanted = tun.get("enable").and_then(|v| v.as_bool()) == Some(true);
    if !wanted {
        return true;
    }
    let Ok(runtime) = crate::mihomo_api::get_mihomo_runtime_config().await else {
        // 查不到运行时配置（内核忙 / 正在重启）不做判断
        return true;
    };
    let runtime_enabled = runtime
        .get("tun")
        .and_then(|t| t.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // 只对固定名字的 utun 设备做网卡检查（自动分配名字时无法判断）
    let device_present = tun
        .get("device")
        .and_then(|d| d.as_str())
        .filter(|d| d.starts_with("utun") && d.len() > 4)
        .map(interface_exists);
    if !tun_needs_repair(wanted, runtime_enabled, device_present) {
        return true;
    }
    {
        let mut last = LAST_TUN_REPAIR.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < TUN_REPAIR_COOLDOWN) {
            return false;
        }
        *last = Some(std::time::Instant::now());
    }
    log::warn!("TUN is enabled in config but missing in core; restarting core");
    match restart_core(app.clone(), false).await {
        Ok(()) => true,
        Err(e) => {
            log::error!("Restart core for TUN failed: {e}");
            false
        }
    }
}

/// 让内核监听 `expected_port`：运行时端口不符（如被占用后为 0）就 PATCH 重绑，
/// 返回最终端口。对照 `manager.ts` 的 `bindMixedPort`。
async fn bind_mixed_port(
    expected_port: u16,
    max_retries: u32,
    base_delay_ms: u64,
) -> Result<Option<u16>, String> {
    for attempt in 1..=max_retries.saturating_add(1) {
        let cfg = crate::mihomo_api::get_mihomo_runtime_config().await?;
        let actual_port = cfg
            .get("mixed-port")
            .and_then(|v| v.as_u64())
            .map(|v| v as u16);
        if actual_port == Some(expected_port) {
            if attempt > 1 {
                log::info!("mixed-port {expected_port} bound successfully on attempt {attempt}");
            }
            return Ok(actual_port);
        }
        if attempt > max_retries {
            return Ok(actual_port);
        }
        log::warn!(
            "mixed-port mismatch: expected {expected_port}, got {:?} (attempt {attempt}/{max_retries})",
            actual_port
        );
        tokio::time::sleep(std::time::Duration::from_millis(
            base_delay_ms * attempt as u64,
        ))
        .await;
        if let Err(e) =
            crate::mihomo_api::patch_mihomo_config(json!({ "mixed-port": expected_port })).await
        {
            log::warn!("PATCH mixed-port failed on attempt {attempt}: {e}");
        }
    }
    Ok(None)
}

/// 验证 mixed-port 是否绑定成功，失败时重试 PATCH，与 `manager.ts` 的 `verifyPortBinding` 一致。
async fn verify_port_binding(app: &tauri::AppHandle) -> Result<(), String> {
    let mihomo_config = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await?;
    let expected_port = match mihomo_config.get("mixed-port").and_then(|v| v.as_u64()) {
        Some(p) if p != 0 => p as u16,
        _ => return Ok(()),
    };

    let actual_port = bind_mixed_port(expected_port, 3, 1000).await?;
    if actual_port != Some(expected_port) {
        log::error!(
            "Failed to bind mixed-port {expected_port} after 3 retries, current port: {:?}. System proxy may not work.",
            actual_port
        );
    }
    Ok(())
}

/// 启动已准备好配置的内核，返回就绪 future（成功后为 `Ok(())`，失败携带原因）。
async fn start_prepared_core(
    app: tauri::AppHandle,
    data_dir: PathBuf,
    config: CoreConfig,
) -> Result<tokio::task::JoinHandle<Result<(), String>>, String> {
    ensure_not_shutting_down()?;

    let mut proc = spawn_core_process(&config)?;
    let pid = proc.id();
    let stdout = proc.stdout.take();
    let stderr = proc.stderr.take();

    if config.detached {
        // 轻量模式：让内核在后台独立运行；不读输出、不等待，只记录 pid。
        set_child_pid(pid);
        write_core_pid_file(&data_dir, pid).await;
        // 丢弃 child handle，内核不受影响（已通过 pid 文件接管）
        drop(proc);
        log::info!(
            "Core process detached successfully on {}, PID: {:?}",
            crate::template::current_platform(),
            pid
        );
        return Ok(tokio::spawn(async { Ok(()) }));
    }

    set_child_pid(pid);
    write_core_pid_file(&data_dir, pid).await;

    let (tx, rx) = tokio::sync::oneshot::channel();
    let cancel = Arc::new(tokio::sync::Notify::new());
    set_cancel_startup(Some(cancel.clone()));

    let log_file = log_file_path(&data_dir);

    // log 模式：stdout 负责就绪信号；post-up 模式：hook 任务负责就绪信号。
    // 用枚举显式分支，让 tx 只在一处被 move。
    match config.startup_mode {
        StartupMode::Log => {
            if let Some(stdout) = stdout {
                let app = app.clone();
                let data_dir = data_dir.clone();
                let log_file = log_file.clone();
                let log_level = config.log_level.clone();
                tauri::async_runtime::spawn(async move {
                    pump_stdout(
                        stdout,
                        log_file,
                        app,
                        data_dir,
                        StartupMode::Log,
                        log_level,
                        tx,
                    )
                    .await;
                });
            } else {
                let _ = tx.send(Err("Core stdout unavailable".into()));
            }
        }
        StartupMode::PostUp => {
            if let Some(stdout) = stdout {
                let app = app.clone();
                let data_dir = data_dir.clone();
                let log_file = log_file.clone();
                // post-up 模式 stdout 只写日志（不负责就绪）
                tauri::async_runtime::spawn(async move {
                    pump_log_only(stdout, log_file).await;
                    let _ = (app, data_dir);
                });
            }
            if let Some(hook) = &config.startup_hook {
                let hook_dir = hook.hook_dir.clone();
                let up_file = hook.up_file.clone();
                let up_file_name = hook.up_file_name.clone();
                let app_for_postup = app.clone();
                let log_level = config.log_level.clone();
                tauri::async_runtime::spawn(async move {
                    if wait_for_up_file(&hook_dir, &up_file, &up_file_name).await {
                        log::info!("Core post-up hook triggered");
                        complete_core_startup(&app_for_postup, &log_level);
                        start_api_streams().await;
                        let _ = tx.send(Ok(()));
                    }
                });
            }
        }
    }

    if let Some(stderr) = stderr {
        let log_file = log_file.clone();
        tauri::async_runtime::spawn(async move {
            pump_log_only(stderr, log_file).await;
        });
    }

    // 监控子进程退出：清理 pid 并在非预期退出时自动重启。
    let app_for_monitor = app.clone();
    let generation = next_core_generation();
    tauri::async_runtime::spawn(async move {
        let status = proc.wait().await;
        log::info!(
            "Core closed, code: {:?}",
            status.as_ref().ok().map(|s| s.code())
        );
        set_child_pid(None);
        // 内核退出：托盘换成出错表情（重启成功后 complete_core_startup 会换回来）
        crate::tray::refresh_tray_icon(&app_for_monitor);
        if !should_auto_restart(phase(), is_restarting()) {
            return;
        }
        if !should_restart_on_exit(generation, current_core_generation()) {
            log::info!("Stale core exit (generation {generation}), a newer core is running");
            return;
        }
        // 频繁退出（启动后很快就挂）时按次数退避，避免和别的重启路径互相打断形成
        // 每秒几十次的重启风暴（2026-12-15 实测 4 分钟重启 1 万次）。
        let fast = record_core_exit(core_uptime_secs()).await;
        if fast >= MAX_FAST_EXITS {
            log::error!(
                "Core exited quickly {fast} times in a row; giving up auto-restart, restart the core manually"
            );
            use tauri_plugin_notification::NotificationExt as _;
            let _ = app_for_monitor
                .notification()
                .builder()
                .title("内核反复启动失败")
                .body("已停止自动重启。请在设置 → 内核里点「重启内核」，或检查内核配置。")
                .show();
            return;
        }
        let backoff = restart_backoff(fast);
        if fast > 1 {
            log::warn!(
                "Core exited quickly {fast} times in a row, waiting {backoff:?} before restart"
            );
        }
        tokio::time::sleep(backoff).await;
        // 等待期间可能有别的重启/停止已经接管，再确认一次
        if !should_auto_restart(phase(), is_restarting())
            || !should_restart_on_exit(generation, current_core_generation())
        {
            return;
        }
        log::info!("Try Restart Core after unexpected exit");
        if let Err(e) = restart_core_after_unexpected_exit(app_for_monitor).await {
            log::error!("Automatic core recovery failed: {e}");
        }
    });

    // 返回一个后台任务作为 readiness handle：就绪/拒绝/超时/取消都会把结果传播给调用方。
    let handle = tokio::spawn(async move {
        let timeout = tokio::time::sleep(CORE_HOOK_TIMEOUT);
        tokio::pin!(timeout);
        tokio::select! {
            _ = cancel.notified() => {
                Err("Core startup was cancelled by a stop request".to_string())
            }
            _ = &mut timeout => {
                Err(format!("Timed out waiting for core API readiness: {}ms", CORE_HOOK_TIMEOUT.as_millis()))
            }
            r = rx => {
                match r {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(e),
                    Err(_) => Err("Core startup readiness channel closed unexpectedly".to_string()),
                }
            }
        }
    });
    Ok(handle)
}

async fn wait_for_up_file(hook_dir: &Path, up_file: &Path, up_file_name: &str) -> bool {
    // 轮询 up 文件，对照 fs.watch 的简化版（轮询 100ms，最多 30s）
    let _ = hook_dir;
    let _ = up_file_name;
    let deadline = std::time::Instant::now() + CORE_HOOK_TIMEOUT;
    while std::time::Instant::now() < deadline {
        if up_file.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

// ---------------------------------------------------------------------------
// start / stop / restart
// ---------------------------------------------------------------------------

async fn start_core_internal(
    app: &tauri::AppHandle,
    detached: bool,
    skip_stop: bool,
) -> Result<tokio::task::JoinHandle<Result<(), String>>, String> {
    ensure_not_shutting_down()?;
    let data_dir = paths::data_dir(app)?;
    let config = prepare_core(app, detached, skip_stop, &PrepareOptions::default()).await?;
    start_prepared_core(app.clone(), data_dir, config).await
}

/// 串行化核心启动（prepare/spawn），返回就绪 future，与 TS `queueCoreStart` 一致。
async fn queue_core_start(
    app: tauri::AppHandle,
    detached: bool,
    skip_stop: bool,
) -> Result<tokio::task::JoinHandle<Result<(), String>>, String> {
    let _guard = OP_QUEUE
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;
    ensure_not_shutting_down()?;
    if !detached && !skip_stop && has_core_process() {
        return Ok(tokio::spawn(async { Ok(()) }));
    }
    start_core_internal(&app, detached, skip_stop).await
}

/// `startCore`。
pub async fn start_core(
    app: tauri::AppHandle,
    detached: bool,
    skip_stop: bool,
) -> Result<(), String> {
    ensure_core_operation_allowed()?;
    let handle = queue_core_start(app, detached, skip_stop).await?;
    handle
        .await
        .map_err(|e| format!("Core start failed: {e}"))?
}

/// `startCoreForStartup`：安全检查通过后由主流程调用，仍受退出状态保护。
pub async fn start_core_for_startup(app: tauri::AppHandle) -> Result<(), String> {
    if phase() == Phase::Blocked {
        return Err(
            "Core startup is unavailable because startup safety checks did not pass".into(),
        );
    }
    ensure_not_shutting_down()?;
    let handle = queue_core_start(app, false, false).await?;
    handle
        .await
        .map_err(|e| format!("Core start failed: {e}"))?
}

async fn stop_core_internal(
    app: &tauri::AppHandle,
    data_dir: &Path,
    force: bool,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if !force {
            // recoverDNS 已迁到 Rust
            let _ = crate::dns::recover_dns(app.clone(), false, None).await;
        }
        let _ = app;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, force);
    }

    let stopped_pid = current_child_pid();
    stop_core_process_and_streams().await;
    cleanup_stopped_core_resources(data_dir, stopped_pid).await;
    Ok(())
}

async fn stop_core_process_and_streams() {
    cancel_active_startup();
    clear_core_ready();
    if let Some(pid) = current_child_pid() {
        send_signal(pid, Signal::Int).await;
        // 必须等旧内核真正退出再继续：旧内核收到 SIGINT 后还要花几百毫秒拆掉自己的
        // utun 网卡和路由。新内核若在这期间启动（同名 utun1500），会被旧内核的清理连带拆掉，
        // 结果新内核 TUN 失效、所有走 TUN 的连接都断，只能重启 app（2026-12-04 实测）。
        wait_process_exit(pid, OLD_CORE_EXIT_GRACE).await;
    }
    set_child_pid(None);
    // 停止事件流
    crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Traffic);
    crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Connections);
    crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Logs);
    crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Memory);
}

async fn cleanup_stopped_core_resources(data_dir: &Path, stopped_pid: Option<u32>) {
    stop_pid_file_core(data_dir, stopped_pid).await;
    crate::core_process::cleanup_socket_file(data_dir).await;
}

/// `stopCore`。
pub async fn stop_core(app: tauri::AppHandle, force: bool) -> Result<(), String> {
    ensure_core_operation_allowed()?;
    let data_dir = paths::data_dir(&app)?;
    let _guard = OP_QUEUE
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;
    stop_core_internal(&app, &data_dir, force).await
}

/// 退出时停止内核（不排队等待启动/重启完成）。
pub async fn stop_core_for_exit(app: tauri::AppHandle) -> Result<(), String> {
    set_phase(Phase::ShuttingDown);
    let data_dir = paths::data_dir(&app)?;
    stop_core_process_and_streams().await;

    #[cfg(target_os = "macos")]
    {
        // recoverDNS force + 750ms timeout（TS stopCoreForExit 用 Promise.allSettled）
        let _ = crate::dns::recover_dns(
            app.clone(),
            true,
            Some(std::time::Duration::from_millis(750)),
        )
        .await;
    }
    cleanup_stopped_core_resources(&data_dir, None).await;
    Ok(())
}

async fn restart_core_once(app: tauri::AppHandle, force_stop: bool) -> Result<(), String> {
    let _guard = OP_QUEUE
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;

    // 两阶段：先 prepare（deferRuntimeSwitch），校验通过后再停旧 core、切换运行时、启动新 core
    let data_dir = paths::data_dir(&app)?;
    let config = prepare_core(
        &app,
        false,
        true,
        &PrepareOptions {
            defer_runtime_switch: true,
        },
    )
    .await?;

    stop_core_internal(&app, &data_dir, force_stop).await?;
    prepare_core_runtime(&app, &data_dir, &config).await?;
    let handle = start_prepared_core(app, data_dir, config).await?;
    handle
        .await
        .map_err(|e| format!("Core start failed: {e}"))?
}

/// 用「重启中」标志包裹一次重启：内部 SIGINT 旧 child 时，进程退出监听器
/// 会看到 `is_restarting()==true` 从而跳过非预期退出的自动重启，避免一次用户启动触发两次重启。
async fn track_core_restart(
    app: tauri::AppHandle,
    force_stop: bool,
    retry: bool,
) -> Result<(), String> {
    set_restarting(true);
    let result = async {
        match restart_core_once(app.clone(), force_stop).await {
            Ok(()) => Ok(()),
            Err(e) => {
                if !retry || phase() == Phase::ShuttingDown {
                    return Err(e);
                }
                log::warn!("Automatic core restart failed (attempt 1/2), retrying: {e}");
                tokio::time::sleep(AUTOMATIC_RESTART_DELAY).await;
                restart_core_once(app, force_stop).await
            }
        }
    }
    .await;
    set_restarting(false);
    result
}

fn restart_core_after_unexpected_exit(
    app: tauri::AppHandle,
) -> futures_util::future::BoxFuture<'static, Result<(), String>> {
    // 装箱以打断「start_prepared_core → monitor → restart → start_prepared_core」的类型递归。
    Box::pin(async move {
        ensure_core_operation_allowed()?;
        track_core_restart(app, true, true).await
    })
}

/// `restartCore(forceStop)`。
pub async fn restart_core(app: tauri::AppHandle, force_stop: bool) -> Result<(), String> {
    ensure_core_operation_allowed()?;
    track_core_restart(app, force_stop, false).await
}

/// `keepCoreAlive`：启动 detached 内核，返回是否成功。
pub async fn keep_core_alive(app: tauri::AppHandle) -> bool {
    match start_core(app.clone(), true, false).await {
        Ok(()) => true,
        Err(e) => {
            log::error!("keepCoreAlive failed: {e}");
            // 对照 TS：轻量模式下内核启动失败时弹出错误框，避免无声退出代理。
            let lang = crate::config::app::get_app_config_value(&app, false)
                .await
                .map(|c| {
                    c.get("language")
                        .and_then(|v| v.as_str())
                        .unwrap_or("zh-CN")
                        .to_string()
                })
                .unwrap_or_else(|_| "zh-CN".to_string());
            let title = crate::i18n::t(&lang, "mihomo.error.coreStartFailed");
            let _ = crate::permissions::show_error_dialog(&app, title, e).await;
            false
        }
    }
}

/// `quitWithoutCore`：启动 detached 内核（轻量模式）后让 app 退出。
pub async fn quit_without_core(app: tauri::AppHandle) {
    log::info!(
        "Starting lightweight mode on platform: {}",
        crate::template::current_platform()
    );
    if !keep_core_alive(app.clone()).await {
        return;
    }
    // startMonitor(true)（Windows 流量监控进程）→ Rust 直接调用。
    let _ = crate::system_handlers::start_monitor(&app).await;
    log::info!("Exiting main process, core will continue running in background");
    app.exit(0);
}

// ---------------------------------------------------------------------------
// 生命周期钩子（供 lib.rs 调用）
// ---------------------------------------------------------------------------

/// 启动时初始化核心状态。
pub fn begin_core_initialization() {
    set_phase(Phase::Initializing);
}

/// 安全检查完成后调用。
pub fn complete_core_initialization(can_start: bool) {
    if phase() != Phase::ShuttingDown {
        set_phase(if can_start {
            Phase::Ready
        } else {
            Phase::Blocked
        });
    }
}

/// `restartCore` channel。
#[tauri::command]
pub async fn restart_core_cmd(app: tauri::AppHandle) -> Result<(), String> {
    restart_core(app.clone(), false).await?;
    // 对照 TS：restartCore 后广播 appConfigUpdated，让渲染层刷新 app-config 派生的状态。
    crate::events::notify(&app, "appConfigUpdated");
    Ok(())
}

/// `quitWithoutCore` channel。
#[tauri::command]
pub async fn quit_without_core_cmd(app: tauri::AppHandle) -> Result<(), String> {
    quit_without_core(app).await;
    Ok(())
}

/// `hasCoreProcess` channel。
#[tauri::command]
pub fn has_core_process_cmd() -> bool {
    has_core_process()
}

/// `coreUptimeSecs` channel：内核就绪后的秒数（未就绪 None）。
#[tauri::command]
pub fn core_uptime_secs_cmd() -> Option<u64> {
    core_uptime_secs()
}

// ---------------------------------------------------------------------------
// 测试辅助（纯逻辑）
// ---------------------------------------------------------------------------

/// build_core_env 的纯逻辑：SAFE_PATHS 追加去重。暴露给测试。
fn append_safe_path(existing: &str, new_path: &str, is_windows: bool) -> String {
    let separator = if is_windows { ";" } else { ":" };
    let parts: Vec<&str> = existing
        .split(separator)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.contains(&new_path) {
        existing.to_string()
    } else {
        parts
            .into_iter()
            .chain(std::iter::once(new_path))
            .collect::<Vec<_>>()
            .join(separator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_latest_generation_restarts() {
        assert!(should_restart_on_exit(5, 5));
        assert!(!should_restart_on_exit(4, 5));
        assert!(!should_restart_on_exit(1, 5));
    }

    #[test]
    fn restart_backoff_grows_and_caps() {
        assert_eq!(restart_backoff(0), Duration::from_millis(300));
        assert_eq!(restart_backoff(1), Duration::from_millis(300));
        assert_eq!(restart_backoff(2), Duration::from_millis(600));
        assert_eq!(restart_backoff(3), Duration::from_millis(1200));
        assert_eq!(restart_backoff(9), Duration::from_secs(30));
        assert_eq!(restart_backoff(100), Duration::from_secs(30));
    }

    #[test]
    fn pid_file_core_only_killed_when_it_is_the_one_we_stopped() {
        // 没有记录（app 刚起来接管残留下）→ 按 pid 文件杀
        assert!(should_kill_pid_file_core(1234, None, true));
        // 文件里的 pid 就是本次停掉的 → 杀
        assert!(should_kill_pid_file_core(1234, Some(1234), true));
        // 文件里是别的重启刚写进去的新内核 → 不能杀
        assert!(!should_kill_pid_file_core(5678, Some(1234), true));
        // 进程已经没了 → 不用杀
        assert!(!should_kill_pid_file_core(1234, Some(1234), false));
    }

    #[test]
    fn detects_tun_permission_error_in_any_case() {
        for line in [
            "level=error msg=\"Start TUN listening error: configure tun interface: operation not permitted\"",
            "level=error msg=\"Start TUN listening error: configure tun interface: Connect: operation not permitted\"",
        ] {
            assert_eq!(
                classify_stdout_line(line, StartupMode::Log),
                StdoutSignalKind::TunPermissionDenied,
                "{line}"
            );
        }
    }

    #[test]
    fn tun_repair_decision() {
        // 配置没开：不管
        assert!(!tun_needs_repair(false, false, Some(false)));
        // 开着且正常
        assert!(!tun_needs_repair(true, true, Some(true)));
        assert!(!tun_needs_repair(true, true, None));
        // 内核报告没开且网卡不存在：才修
        assert!(tun_needs_repair(true, false, Some(false)));
        // 只有一个条件成立不修（避免 TUN 正常时误判）
        assert!(!tun_needs_repair(true, false, None));
        assert!(!tun_needs_repair(true, false, Some(true)));
        assert!(!tun_needs_repair(true, true, Some(false)));
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn append_safe_path_dedupes() {
        assert_eq!(append_safe_path("/a:/b", "/c", false), "/a:/b:/c");
        assert_eq!(append_safe_path("/a:/b", "/a", false), "/a:/b");
        assert_eq!(append_safe_path("", "/a", false), "/a");
        assert_eq!(
            append_safe_path("C:\\a;D:\\b", "E:\\c", true),
            "C:\\a;D:\\b;E:\\c"
        );
    }

    #[test]
    fn random_hex_is_32_digits() {
        let s = random_hex();
        assert_eq!(s.len(), 32);
        assert!(s.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn work_config_path_uses_work_or_profile() {
        let d = Path::new("/data");
        assert_eq!(
            work_config_path(d, false, Some("abc")),
            Path::new("/data/work/config.yaml")
        );
        assert_eq!(
            work_config_path(d, true, Some("abc")),
            Path::new("/data/work/abc/config.yaml")
        );
        assert_eq!(
            work_config_path(d, true, None),
            Path::new("/data/work/default/config.yaml")
        );
    }

    #[test]
    fn auto_restart_decision_skips_when_restarting() {
        // m1-01：用户主动 restartCore 会置 restarting=true，非预期退出监听器不应再出发自动重启。
        assert!(should_auto_restart(Phase::Ready, false));
        assert!(!should_auto_restart(Phase::Ready, true));
        assert!(!should_auto_restart(Phase::ShuttingDown, false));
        assert!(!should_auto_restart(Phase::Blocked, false));
        assert!(!should_auto_restart(Phase::Initializing, false));
    }

    #[test]
    fn core_uptime_returns_none_before_ready() {
        assert_eq!(uptime_secs_since(None), None);
        let now = std::time::Instant::now();
        assert_eq!(uptime_secs_since(Some(now)), Some(0));
    }

    #[test]
    fn classifies_stdout_readiness_and_errors() {
        // m1-02：TUN / 控制器监听错误必须是 Reject，API 就绪是 ApiReady。
        assert_eq!(
            classify_stdout_line(
                "configure tun interface: operation not permitted",
                StartupMode::Log
            ),
            StdoutSignalKind::TunPermissionDenied
        );
        let controller_err = if cfg!(target_os = "windows") {
            "External controller pipe listen error: ..."
        } else {
            "External controller unix listen error: ..."
        };
        assert_eq!(
            classify_stdout_line(controller_err, StartupMode::Log),
            StdoutSignalKind::ControllerListenError
        );
        let api_ready = if cfg!(target_os = "windows") {
            "RESTful API pipe listening at ..."
        } else {
            "RESTful API unix listening at ..."
        };
        assert_eq!(
            classify_stdout_line(api_ready, StartupMode::Log),
            StdoutSignalKind::ApiReady
        );
        assert_eq!(
            classify_stdout_line(api_ready, StartupMode::PostUp),
            StdoutSignalKind::None
        );
        assert_eq!(
            classify_stdout_line("some unrelated log line", StartupMode::Log),
            StdoutSignalKind::None
        );
    }
}

//! mihomo 内核 HTTP API 与事件流（L1 part B）。
//!
//! 行为对照 `src/main/core/mihomoApi.ts`。通过内核的外部控制器（Unix socket /
//! Windows 命名管道）发 HTTP，用 `tokio-tungstenite` 走自定义流订阅 traffic/memory/
//! logs/connections 事件流，再用 Tauri `emit` 推给前端（事件名与 Node 一致）。
//!
//! 内核已由 Rust 自身管理（见 `core_manager.rs`），IPC 路径里的 pid 用 Rust 进程 pid
//! （见 `get_mihomo_ipc_path`，与 `core_process::get_mihomo_ipc_path` 一致）；内核启停/
//! 存在性判断（hasCoreProcess、restartCore 等）与 profile 生成（generateProfile /
//! getRuntimeConfig）也都已迁到 Rust。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 64 << 20; // 64 MiB 上限，防止异常响应占满内存
/// 测速并发上限（同时发起的 delay/healthcheck 请求数）。
const DELAY_CONCURRENCY: usize = 8;
/// 测速参数短时缓存 TTL（对应 TS 的 `_delayConfigCache` 500ms）。
const DELAY_CONFIG_CACHE_MS: u64 = 500;
/// 流重连：最大重试次数、基准间隔、指数退避上限。
const MAX_RETRY: u32 = 10;
const RECONNECT_INTERVAL_MS: u64 = 1000;
const RECONNECT_MAX_INTERVAL_MS: u64 = 30000;
const PROVIDER_DETAIL_FETCH_THRESHOLD: usize = 8;

/// 测试专用：覆盖内核 IPC 路径（真实内核集成测试指向临时 socket）。
#[cfg(test)]
static TEST_IPC_PATH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

// ---------------------------------------------------------------------------
// 纯函数
// ---------------------------------------------------------------------------

/// 与 JS `encodeURIComponent` 一致（不编码 A-Za-z0-9 - _ . ! ~ * ' ( )）。
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(c);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// 把 `&(key, value)` 拼成 `k=v` 形式的 query（值做 URI 组件编码），与 axios 的 `params` 一致。
pub fn encode_query(params: &[(&str, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{k}={}", encode_uri_component(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// 流量格式化，与 `src/main/utils/calc.ts` 的 `calcTraffic` 一致。
pub fn calc_traffic(byte: f64) -> String {
    if byte < 1024.0 {
        return format!("{byte} B");
    }
    let mut v = byte / 1024.0;
    for unit in ["KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"] {
        if v < 1024.0 {
            return format!("{} {unit}", format_num_string(v));
        }
        v /= 1024.0;
    }
    format!("{} {}", format_num_string(v), "YB")
}

fn format_num_string(num: f64) -> String {
    let s = format!("{num:.2}");
    if s.len() <= 5 {
        s
    } else if s.len() == 6 {
        format!("{num:.1}")
    } else {
        format!("{}", num.round())
    }
}

/// 托盘图标状态（sysproxy + tun），与 `calculateTrayIconStatus` 一致。
pub fn calculate_tray_icon_status(sys_proxy_enabled: bool, tun_enabled: bool) -> &'static str {
    if sys_proxy_enabled && tun_enabled {
        "red"
    } else if sys_proxy_enabled {
        "blue"
    } else if tun_enabled {
        "green"
    } else {
        "white"
    }
}

// ---------------------------------------------------------------------------
// IPC 路径
// ---------------------------------------------------------------------------

/// 内核 IPC 路径，与 `manager.ts` 的 `getMihomoIpcPath` 一致。
///
/// 内核由 Rust 进程管理，用 Rust 进程 pid（与 `core_process::get_mihomo_ipc_path` 一致）。
pub fn get_mihomo_ipc_path() -> String {
    #[cfg(test)]
    if let Ok(guard) = TEST_IPC_PATH.lock()
        && let Some(path) = guard.as_ref()
    {
        return path.clone();
    }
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
        let uid = unsafe { libc::getuid() };
        crate::core_process::unix_ipc_path(uid, pid)
    }
}

// ---------------------------------------------------------------------------
// 最小 HTTP 客户端（Unix socket / Windows 命名管道）
// ---------------------------------------------------------------------------

/// 一个 `GET /ping` 之类的请求不区分 body，这里统一拼请求头。
fn build_request(method: &str, path_and_query: &str, body: Option<&str>) -> Vec<u8> {
    let mut req = format!(
        "{method} {path_and_query} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if let Some(b) = body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    if let Some(b) = body {
        bytes.extend_from_slice(b.as_bytes());
    }
    bytes
}

/// 解析响应头，返回 (status, content_length, chunked, header_len)。
fn parse_response_headers(head: &str) -> Result<(u16, Option<usize>, bool), String> {
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("bad status line: {status_line}"))?;

    let mut content_length = None;
    let mut chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => content_length = v.trim().parse::<usize>().ok(),
                "transfer-encoding" => chunked = v.trim().to_ascii_lowercase().contains("chunked"),
                _ => {}
            }
        }
    }
    Ok((status, content_length, chunked))
}

/// 从字节缓冲里找响应头结束位置（\r\n\r\n）。
fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

/// 读取 body：处理 Content-Length 和 chunked 两种编码。返回完整 body 或头部结束后的原始字节。
fn decode_body(
    head_end: usize,
    content_length: Option<usize>,
    chunked: bool,
    full: &[u8],
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if let Some(len) = content_length {
        if len > MAX_RESPONSE_BYTES {
            return Err("response too large".to_string());
        }
        out.extend_from_slice(&full[head_end..head_end + len]);
        return Ok(out);
    }
    if chunked {
        let mut pos = head_end;
        loop {
            // 读 chunk size 行
            let Some(line_end) = find_line_end(&full[pos..]) else {
                break;
            };
            let size_line = String::from_utf8_lossy(&full[pos..pos + line_end]).to_string();
            let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or("0"), 16)
                .map_err(|_| format!("bad chunk size: {size_line}"))?;
            pos += line_end + 2;
            if size == 0 {
                break;
            }
            if out.len() + size > MAX_RESPONSE_BYTES {
                return Err("response too large".to_string());
            }
            out.extend_from_slice(&full[pos..pos + size]);
            pos += size + 2; // 跳过 data 后的 \r\n
        }
        return Ok(out);
    }
    // 无 Content-Length 且非 chunked：读到连接关闭，body 就是 head_end 之后的所有字节。
    out.extend_from_slice(&full[head_end..]);
    Ok(out)
}

fn find_line_end(s: &[u8]) -> Option<usize> {
    s.windows(2).position(|w| w == b"\r\n")
}

/// 在 unix socket 上发一个 HTTP 请求并返回 (status, body_json)。
#[cfg(unix)]
async fn http_request_unix(
    path: &str,
    request: &[u8],
    timeout: Duration,
) -> Result<(u16, Value), String> {
    let fut = async {
        let mut stream = tokio::net::UnixStream::connect(path)
            .await
            .map_err(|e| format!("connect {path}: {e}"))?;
        stream
            .write_all(request)
            .await
            .map_err(|e| format!("write: {e}"))?;

        let mut full = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                break;
            }
            full.extend_from_slice(&buf[..n]);
            if full.len() > MAX_RESPONSE_BYTES + 1024 * 1024 {
                return Err("response too large".to_string());
            }
            // 只要读到了完整头 + 完整 body（Content-Length 或连接关闭）就结束。
            if parse_and_complete(&full) {
                break;
            }
        }
        decode_full_response(&full)
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("request {path} timed out"))?
}

/// 判断当前缓冲是否已收齐响应（读取到 header 后，若 Content-Length 已满足则完成；
/// chunked / close 由连接关闭或下一轮判断；这里保守地只在 Content-Length 满足时短路）。
fn parse_and_complete(full: &[u8]) -> bool {
    let Some(head_end) = find_header_end(full) else {
        return false;
    };
    let head = String::from_utf8_lossy(&full[..head_end]).to_string();
    if let Ok((_, Some(len), _)) = parse_response_headers(&head)
        && full.len() >= head_end + len
    {
        return true;
    }
    false
}

fn decode_full_response(full: &[u8]) -> Result<(u16, Value), String> {
    let head_end = find_header_end(full).ok_or_else(|| "no response header".to_string())?;
    let head = String::from_utf8_lossy(&full[..head_end]).to_string();
    let (status, content_length, chunked) = parse_response_headers(&head)?;
    let body = decode_body(head_end, content_length, chunked, full)?;
    let json = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap_or(Value::Null)
    };
    Ok((status, json))
}

#[cfg(not(unix))]
async fn http_request_unix(
    _path: &str,
    _request: &[u8],
    _timeout: Duration,
) -> Result<(u16, Value), String> {
    Err("mihomo ipc over unix socket is not available on this platform".to_string())
}

/// Windows 命名管道上的 HTTP 请求（best-effort）。
#[cfg(windows)]
async fn http_request_pipe(
    path: &str,
    request: &[u8],
    timeout: Duration,
) -> Result<(u16, Value), String> {
    use tokio::net::windows::named_pipe::ClientOptions;

    let pipe_name = path.trim_start_matches(r"\\.\pipe\").to_string();
    let fut = async {
        let mut stream = ClientOptions::new()
            .open(&pipe_name)
            .map_err(|e| format!("open pipe {pipe_name}: {e}"))?;
        stream
            .write_all(request)
            .await
            .map_err(|e| format!("write: {e}"))?;
        let mut full = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                break;
            }
            full.extend_from_slice(&buf[..n]);
            if full.len() > MAX_RESPONSE_BYTES + 1024 * 1024 {
                return Err("response too large".to_string());
            }
            if parse_and_complete(&full) {
                break;
            }
        }
        decode_full_response(&full)
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("request {pipe_name} timed out"))?
}

#[cfg(not(windows))]
async fn http_request_pipe(
    _path: &str,
    _request: &[u8],
    _timeout: Duration,
) -> Result<(u16, Value), String> {
    Err("mihomo ipc over named pipe is not available on this platform".to_string())
}

fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

/// 发一个 mihomo HTTP 请求，返回解析后的 JSON body（非 2xx 抛错，错误信息带上 body）。
async fn http_request(
    method: &str,
    path_and_query: &str,
    body: Option<Value>,
    timeout: Duration,
) -> Result<Value, String> {
    let request = build_request(
        method,
        path_and_query,
        body.map(|b| b.to_string()).as_deref(),
    );
    let ipc_path = get_mihomo_ipc_path();
    let (status, json) = if cfg!(windows) {
        http_request_pipe(&ipc_path, &request, timeout).await
    } else {
        http_request_unix(&ipc_path, &request, timeout).await
    }
    .map_err(|e| e.to_string())?;

    if !is_success(status) {
        let detail = if json.is_null() {
            String::new()
        } else {
            format!(": {json}")
        };
        return Err(format!("mihomo HTTP {status}{detail}"));
    }
    Ok(json)
}

/// 常规请求（15s 超时）。
pub(crate) async fn http(
    method: &str,
    path_and_query: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    http_rt(method, path_and_query, body, HTTP_TIMEOUT).await
}

/// rust-bridge 低层直通请求（供 node 侧 shim 的 `getAxios` 使用）。
///
/// 参数形如 `[method, pathWithQuery, body?, timeoutMs?]`，返回内核响应 JSON。
/// body 为 `Value::Null` 表示无 body；timeoutMs 缺省 15000。
pub async fn bridge_http_request(args: Vec<Value>) -> Result<Value, String> {
    let method = args
        .first()
        .and_then(|a| a.as_str())
        .ok_or_else(|| "mihomo_http: method missing".to_string())?
        .to_string();
    let path_query = args
        .get(1)
        .and_then(|a| a.as_str())
        .ok_or_else(|| "mihomo_http: path missing".to_string())?
        .to_string();
    let body = match args.get(2) {
        Some(Value::Null) | None => None,
        Some(v) => Some(v.clone()),
    };
    let timeout_ms = args.get(3).and_then(|a| a.as_u64()).unwrap_or(15000);
    http_rt(
        &method,
        &path_query,
        body,
        Duration::from_millis(timeout_ms),
    )
    .await
}

async fn http_rt(
    method: &str,
    path_and_query: &str,
    body: Option<Value>,
    timeout: Duration,
) -> Result<Value, String> {
    http_request(method, path_and_query, body, timeout).await
}

// ---------------------------------------------------------------------------
// 测速参数缓存 + 并发限制
// ---------------------------------------------------------------------------

/// 测速参数缓存（500ms TTL），对应 TS 的 `_delayConfigCache`。
const DELAY_DEFAULT_URL: &str = "https://www.gstatic.com/generate_204";
const DELAY_DEFAULT_TIMEOUT: u64 = 5000;

static DELAY_CACHE: std::sync::Mutex<Option<(String, u64, Instant)>> = std::sync::Mutex::new(None);
/// 测速并发上限 8。
static DELAY_SEM: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();

fn delay_sem() -> &'static tokio::sync::Semaphore {
    DELAY_SEM.get_or_init(|| tokio::sync::Semaphore::new(DELAY_CONCURRENCY))
}

/// 从 app config 解析测速参数。与 TS `getDelayConfig` 一致：
/// `delayTestUrl` 空字符串当作未传，`delayTestTimeout` 为 0 / 缺失时回退默认值。
fn resolve_delay_config(cfg: &Value) -> (String, u64) {
    let url = cfg
        .get("delayTestUrl")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| DELAY_DEFAULT_URL.to_string());
    let timeout = cfg
        .get("delayTestTimeout")
        .and_then(|v| v.as_u64())
        .filter(|t| *t != 0)
        .unwrap_or(DELAY_DEFAULT_TIMEOUT);
    (url, timeout)
}

async fn get_delay_config<R: Runtime>(app: &AppHandle<R>) -> Result<(String, u64), String> {
    let now = Instant::now();
    if let Some((url, timeout, ts)) = DELAY_CACHE.lock().ok().and_then(|g| g.clone())
        && now.duration_since(ts) < Duration::from_millis(DELAY_CONFIG_CACHE_MS)
    {
        return Ok((url, timeout));
    }
    let cfg = crate::config::app::get_app_config_impl(app, false).await?;
    let (url, timeout) = resolve_delay_config(&cfg);
    if let Ok(mut g) = DELAY_CACHE.lock() {
        *g = Some((url.clone(), timeout, now));
    }
    Ok((url, timeout))
}

// ---------------------------------------------------------------------------
// API 函数（返回 Value，供 tauri 命令 / rust-bridge 共用）
// ---------------------------------------------------------------------------

pub async fn mihomo_version() -> Result<Value, String> {
    http("GET", "/version", None).await
}

pub async fn get_mihomo_runtime_config() -> Result<Value, String> {
    http("GET", "/configs", None).await
}

pub async fn patch_mihomo_config(patch: Value) -> Result<(), String> {
    let patch_config = || async {
        http("PATCH", "/configs", Some(patch.clone())).await?;
        Ok::<(), String>(())
    };

    // 内核未运行时先重启（TS：hasCoreProcess() == false && app.isReady()）
    if !crate::core_manager::has_core_process() {
        log::warn!("Core is not running, restarting core before config patch");
        restart_core_from_app().await?;
    }

    match patch_config().await {
        Ok(()) => Ok(()),
        Err(e) => {
            if crate::core_manager::has_core_process() {
                return Err(e);
            }
            log::warn!("Core exited before config patch completed, restarting core");
            restart_core_from_app().await?;
            patch_config().await
        }
    }
}

pub async fn mihomo_close_connection(id: &str) -> Result<Value, String> {
    http(
        "DELETE",
        &format!("/connections/{}", encode_uri_component(id)),
        None,
    )
    .await
}

pub async fn mihomo_close_all_connections() -> Result<Value, String> {
    http("DELETE", "/connections", None).await
}

pub async fn mihomo_rules() -> Result<Value, String> {
    http("GET", "/rules", None).await
}

pub async fn mihomo_rules_disable(rules: Value) -> Result<Value, String> {
    http("PATCH", "/rules/disable", Some(rules)).await
}

pub async fn mihomo_proxies() -> Result<Value, String> {
    let mut proxies = http("GET", "/proxies", None).await?;
    // 内核重启会清空测速历史，用缓存补回
    crate::delay_cache::fill_proxies_response(&mut proxies);
    if proxies
        .get("proxies")
        .and_then(|p| p.get("GLOBAL"))
        .is_none()
    {
        return Err("GLOBAL proxy not found".to_string());
    }
    Ok(proxies)
}

fn is_mihomo_group(proxy: &Value) -> bool {
    proxy.get("all").is_some()
}

async fn mihomo_proxy_provider(name: &str) -> Result<Value, String> {
    http(
        "GET",
        &format!("/providers/proxies/{}", encode_uri_component(name)),
        None,
    )
    .await
}

async fn resolve_provider_proxies(
    names: &std::collections::HashSet<String>,
    provider_names: &std::collections::HashSet<String>,
    fallback_to_all: bool,
) -> Result<std::collections::HashMap<String, Value>, String> {
    if names.is_empty() {
        return Ok(Default::default());
    }

    let providers: Vec<Value> =
        if fallback_to_all || provider_names.len() > PROVIDER_DETAIL_FETCH_THRESHOLD {
            let all = mihomo_proxy_providers().await?;
            all.get("providers")
                .and_then(|p| p.as_object())
                .map(|o| o.values().cloned().collect())
                .unwrap_or_default()
        } else {
            let futures: Vec<_> = provider_names
                .iter()
                .map(|name| mihomo_proxy_provider(name))
                .collect();
            let results = futures_util::future::join_all(futures).await;
            results.into_iter().filter_map(|r| r.ok()).collect()
        };

    let mut out = std::collections::HashMap::new();
    for mut provider in providers {
        crate::delay_cache::fill_provider(&mut provider);
        if let Some(proxies_arr) = provider.get("proxies").and_then(|p| p.as_array()) {
            for proxy in proxies_arr {
                if let Some(name) = proxy.get("name").and_then(|n| n.as_str())
                    && names.contains(name)
                {
                    out.insert(name.to_string(), proxy.clone());
                }
            }
        }
    }
    Ok(out)
}

/// `mihomoGroups(includeHidden)`：合并 runtime proxy-groups 与 provider 节点。
pub async fn mihomo_groups<R: Runtime>(
    app: &AppHandle<R>,
    include_hidden: bool,
) -> Result<Value, String> {
    let mode = crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .map(|c| {
            c.get("mode")
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "rule".to_string())
        })
        .unwrap_or_else(|_| "rule".to_string());
    if mode == "direct" {
        return Ok(json!([]));
    }

    let (proxies, runtime) = tokio::try_join!(mihomo_proxies(), async {
        Ok::<_, String>(runtime_config())
    })?;

    let proxies_map = proxies.get("proxies").cloned().unwrap_or(json!({}));
    let mut raw_groups: Vec<(Value, Vec<String>)> = Vec::new();

    if let Some(groups) = runtime.get("proxy-groups").and_then(|g| g.as_array()) {
        for group in groups {
            let Some(name) = group.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let Some(proxy) = proxies_map.get(name) else {
                continue;
            };
            if !is_mihomo_group(proxy) {
                continue;
            }
            let hidden = proxy
                .get("hidden")
                .and_then(|h| h.as_bool())
                .unwrap_or(false);
            if !include_hidden && hidden {
                continue;
            }
            let mut group_val = proxy.clone();
            if let Some(url) = group.get("url") {
                group_val["testUrl"] = url.clone();
            }
            let providers = group
                .get("use")
                .and_then(|u| u.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            raw_groups.push((group_val, providers));
        }
    }

    if !raw_groups
        .iter()
        .any(|(g, _)| g.get("name").and_then(|n| n.as_str()) == Some("GLOBAL"))
        && let Some(global) = proxies_map.get("GLOBAL")
        && is_mihomo_group(global)
    {
        let hidden = global
            .get("hidden")
            .and_then(|h| h.as_bool())
            .unwrap_or(false);
        if include_hidden || !hidden {
            raw_groups.push((global.clone(), Vec::new()));
        }
    }

    let mut missing_proxy_names: std::collections::HashSet<String> = Default::default();
    let mut provider_names: std::collections::HashSet<String> = Default::default();
    let mut fallback_to_all = false;
    for (group, providers) in &raw_groups {
        let proxy_names = group
            .get("all")
            .and_then(|a| a.as_array())
            .cloned()
            .unwrap_or_default();
        for name in proxy_names {
            let Some(name) = name.as_str() else { continue };
            if proxies_map.get(name).is_none() {
                missing_proxy_names.insert(name.to_string());
                if !providers.is_empty() {
                    for p in providers {
                        provider_names.insert(p.clone());
                    }
                } else {
                    fallback_to_all = true;
                }
            }
        }
    }

    let provider_proxies =
        resolve_provider_proxies(&missing_proxy_names, &provider_names, fallback_to_all).await?;

    let mut groups: Vec<Value> = Vec::new();
    for (mut group, _) in raw_groups {
        let new_all: Vec<Value> = group
            .get("all")
            .and_then(|a| a.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|name| {
                let key = name.as_str()?;
                proxies_map
                    .get(key)
                    .cloned()
                    .or_else(|| provider_proxies.get(key).cloned())
            })
            .collect();
        group["all"] = Value::Array(new_all);
        groups.push(group);
    }

    if mode == "global"
        && let Some(pos) = groups
            .iter()
            .position(|g| g.get("name").and_then(|n| n.as_str()) == Some("GLOBAL"))
        && pos > 0
    {
        let g = groups.remove(pos);
        groups.insert(0, g);
    }
    Ok(Value::Array(groups))
}

/// 取节点的延迟：从 `history` 最后一条取 `delay`；无历史返回 -1。
pub fn proxy_last_delay(proxy: &Value) -> i64 {
    proxy
        .get("history")
        .and_then(|h| h.as_array())
        .and_then(|a| a.last())
        .and_then(|e| e.get("delay"))
        .and_then(|d| d.as_i64())
        .unwrap_or(-1)
}

/// 取节点的 alive：优先 `extra[url].alive`，其次顶层 `alive`，缺省 false。
pub fn proxy_alive(proxy: &Value, url: Option<&str>) -> bool {
    let from_extra = url.and_then(|u| {
        proxy
            .get("extra")
            .and_then(|e| e.get(u))
            .and_then(|s| s.get("alive"))
    });
    from_extra
        .or_else(|| proxy.get("alive"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 把 `mihomo_groups` 的结果投影成弹窗 UI 需要的紧凑结构。
///
/// 每组：`name/type/now/hidden/testUrl/all`；每个节点：`name/type/now?/delay/providerName?/alive`。
/// 纯函数，便于用固定 fixture 单测。
pub fn project_groups_compact(groups: &Value) -> Value {
    let Value::Array(groups) = groups else {
        return json!([]);
    };
    let out: Vec<Value> = groups.iter().filter_map(project_group_compact).collect();
    Value::Array(out)
}

fn project_group_compact(group: &Value) -> Option<Value> {
    let name = group.get("name")?;
    let mut g = serde_json::Map::new();
    g.insert("name".into(), name.clone());
    if let Some(t) = group.get("type") {
        g.insert("type".into(), t.clone());
    }
    if let Some(now) = group.get("now") {
        g.insert("now".into(), now.clone());
    }
    g.insert(
        "hidden".into(),
        json!(
            group
                .get("hidden")
                .and_then(|h| h.as_bool())
                .unwrap_or(false)
        ),
    );
    if let Some(url) = group.get("testUrl") {
        g.insert("testUrl".into(), url.clone());
    }
    let test_url = group.get("testUrl").and_then(|u| u.as_str());
    let all: Vec<Value> = group
        .get("all")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| project_proxy_compact(p, test_url))
                .collect()
        })
        .unwrap_or_default();
    g.insert("all".into(), Value::Array(all));
    Some(Value::Object(g))
}

fn project_proxy_compact(proxy: &Value, test_url: Option<&str>) -> Option<Value> {
    let name = proxy.get("name")?;
    let mut p = serde_json::Map::new();
    p.insert("name".into(), name.clone());
    if let Some(t) = proxy.get("type") {
        p.insert("type".into(), t.clone());
    }
    // 组节点（group 类型）才有 now 字段
    if let Some(now) = proxy.get("now") {
        p.insert("now".into(), now.clone());
    }
    p.insert("delay".into(), json!(proxy_last_delay(proxy)));
    // 空 provider-name（内核给非 provider 节点是 ""）当作没有。
    if let Some(pn) = proxy
        .get("provider-name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        p.insert("providerName".into(), json!(pn));
    }
    p.insert("alive".into(), json!(proxy_alive(proxy, test_url)));
    Some(Value::Object(p))
}

pub async fn mihomo_proxy_providers() -> Result<Value, String> {
    let mut resp = http("GET", "/providers/proxies", None).await?;
    if let Some(map) = resp.get_mut("providers").and_then(|p| p.as_object_mut()) {
        for provider in map.values_mut() {
            crate::delay_cache::fill_provider(provider);
        }
    }
    Ok(resp)
}

pub async fn mihomo_update_proxy_providers(name: &str) -> Result<Value, String> {
    http(
        "PUT",
        &format!("/providers/proxies/{}", encode_uri_component(name)),
        None,
    )
    .await
}

pub async fn mihomo_rule_providers() -> Result<Value, String> {
    http("GET", "/providers/rules", None).await
}

pub async fn mihomo_update_rule_providers(name: &str) -> Result<Value, String> {
    http(
        "PUT",
        &format!("/providers/rules/{}", encode_uri_component(name)),
        None,
    )
    .await
}

pub async fn mihomo_change_proxy(group: &str, proxy: &str) -> Result<Value, String> {
    http(
        "PUT",
        &format!("/proxies/{}", encode_uri_component(group)),
        Some(json!({ "name": proxy })),
    )
    .await
}

pub async fn mihomo_unfixed_proxy(group: &str) -> Result<Value, String> {
    http(
        "DELETE",
        &format!("/proxies/{}", encode_uri_component(group)),
        None,
    )
    .await
}

pub async fn mihomo_upgrade_geo() -> Result<Value, String> {
    http("POST", "/configs/geo", None).await
}

/// 测速，受并发上限 8 限制。
/// 网络切换后探测内核出站：测内置的 DIRECT 出站，不经过测速并发限制，也不写延迟缓存。
pub async fn probe_direct_delay(url: &str, timeout_ms: u64) -> Result<Value, String> {
    proxy_delay_request("DIRECT", url.to_string(), timeout_ms, None).await
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.is_empty())
}

/// 发起单次节点测速请求（provider 为空字符串等同未传，走普通节点测速路径）。
async fn proxy_delay_request(
    proxy: &str,
    url: String,
    timeout: u64,
    provider: Option<String>,
) -> Result<Value, String> {
    // 与 TS 的 `provider ? ... : ...` 一致：空字符串当作未传。
    // 内核给非 provider 节点的 provider-name 就是 ""，当成 provider 会请求到 404。
    let provider = non_empty(provider);
    let path = match &provider {
        Some(p) => format!(
            "/providers/proxies/{}/{}/healthcheck",
            encode_uri_component(p),
            encode_uri_component(proxy)
        ),
        None => format!("/proxies/{}/delay", encode_uri_component(proxy)),
    };
    let query = encode_query(&[("url", url), ("timeout", timeout.to_string())]);
    http("GET", &format!("{path}?{query}"), None).await
}

pub async fn mihomo_proxy_delay<R: Runtime>(
    app: &AppHandle<R>,
    proxy: &str,
    url: Option<String>,
    provider: Option<String>,
) -> Result<Value, String> {
    let _guard = delay_sem().acquire().await.map_err(|e| e.to_string())?;
    let (test_url, timeout) = get_delay_config(app).await?;
    let url = non_empty(url).unwrap_or(test_url);
    let result = proxy_delay_request(proxy, url.clone(), timeout, provider).await;
    crate::delay_cache::record_proxy_delay(proxy, &url, &result);
    result
}

/// 发起单次组测速请求。
async fn group_delay_request(group: &str, url: String, timeout: u64) -> Result<Value, String> {
    let query = encode_query(&[("url", url), ("timeout", timeout.to_string())]);
    http(
        "GET",
        &format!("/group/{}/delay?{query}", encode_uri_component(group)),
        None,
    )
    .await
}

pub async fn mihomo_group_delay<R: Runtime>(
    app: &AppHandle<R>,
    group: &str,
    url: Option<String>,
) -> Result<Value, String> {
    let _guard = delay_sem().acquire().await.map_err(|e| e.to_string())?;
    let (test_url, timeout) = get_delay_config(app).await?;
    let url = non_empty(url).unwrap_or(test_url);
    let result = group_delay_request(group, url.clone(), timeout).await;
    crate::delay_cache::record_group_delay(&url, &result);
    result
}

/// 分批测速进度节流：至少间隔 `interval` 才允许再发一次进度事件；`done` 始终放行。
///
/// 返回 (是否应发出, 新 last_emit)。纯函数便于测试。
pub fn should_emit_batch_progress(
    last_emit: Option<std::time::Instant>,
    now: std::time::Instant,
    interval: Duration,
    done: bool,
) -> (bool, Option<std::time::Instant>) {
    if done {
        return (true, Some(now));
    }
    match last_emit {
        Some(t) if now.duration_since(t) < interval => (false, last_emit),
        _ => (true, Some(now)),
    }
}

/// 分批测速：按 `names` 顺序测给定节点，受并发上限限制，每完成一个写入延迟缓存并
/// 节流发射 `delayBatchProgress` 事件，最后发 `done: true`。返回全部结果。
///
/// `names` 由前端按「当前节点、同地区、其余」的顺序传入；这里保持该顺序。
/// 组内节点名 → provider 名（只收录非空 provider-name）。查询失败时返回空表，按普通节点测速。
async fn provider_names_by_proxy<R: Runtime>(
    app: &AppHandle<R>,
    group: &str,
) -> std::collections::HashMap<String, String> {
    let groups = mihomo_groups(app, true).await.unwrap_or(Value::Null);
    provider_map_for_group(&groups, group)
}

/// 纯函数：从 mihomo_groups 结果里取指定组的 节点名 → provider-name。
pub fn provider_map_for_group(
    groups: &Value,
    group: &str,
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Some(g) = groups.as_array().and_then(|a| {
        a.iter()
            .find(|g| g.get("name").and_then(|n| n.as_str()) == Some(group))
    }) else {
        return out;
    };
    for p in g
        .get("all")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        if let (Some(name), Some(provider)) = (
            p.get("name").and_then(|v| v.as_str()),
            p.get("provider-name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty()),
        ) {
            out.insert(name.to_string(), provider.to_string());
        }
    }
    out
}

/// 第一轮超时的节点要不要补测：有超时就补测，但全部超时（多半是网络断了）时不补，免得白等一轮。
/// 只测一个节点（点当前节点单测）时也补测，单测误判超时最显眼。
fn should_retry_failed(failed: usize, total: usize) -> bool {
    failed > 0 && (failed < total || total == 1)
}

pub async fn mihomo_group_delay_batch<R: Runtime>(
    app: &AppHandle<R>,
    group: &str,
    names: Vec<String>,
    url: Option<String>,
) -> Result<Value, String> {
    let (test_url, timeout) = get_delay_config(app).await?;
    let test_url = non_empty(url).unwrap_or(test_url);

    // 来自 proxy-provider 的节点必须走 /providers/proxies/{p}/{name}/healthcheck，
    // 否则 /proxies/{name}/delay 会 404、显示成超时。前端只传节点名，这里查一次 provider。
    let providers = std::sync::Arc::new(provider_names_by_proxy(app, group).await);

    let results = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let last_emit = std::sync::Arc::new(std::sync::Mutex::new(None::<std::time::Instant>));
    let app = app.clone();
    let test_url_owned = test_url.clone();

    let names_len = names.len();
    let futures = names.into_iter().map(|name| {
        let app = app.clone();
        let results = results.clone();
        let last_emit = last_emit.clone();
        let test_url = test_url_owned.clone();
        let providers = providers.clone();
        async move {
            let _guard = delay_sem().acquire().await.map_err(|e| e.to_string())?;
            let provider = providers.get(&name).cloned();
            let single = proxy_delay_request(&name, test_url.clone(), timeout, provider).await;
            let delay = single
                .as_ref()
                .ok()
                .and_then(|v| v.get("delay"))
                .and_then(|d| d.as_u64())
                .unwrap_or(0);

            // 写入延迟缓存 + 累积结果
            {
                let mut map = results.lock().unwrap_or_else(|e| e.into_inner());
                map.insert(name.clone(), delay);
            }
            crate::delay_cache::record_proxy_delay(&name, &test_url, &single);

            // 节流发射进度
            let emit_now = {
                let mut last = last_emit.lock().unwrap_or_else(|e| e.into_inner());
                let (should, new_last) = should_emit_batch_progress(
                    *last,
                    std::time::Instant::now(),
                    Duration::from_millis(200),
                    false,
                );
                *last = new_last;
                should
            };
            if emit_now {
                let snapshot = results
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .map(|(k, v)| (k.clone(), json!(v)))
                    .collect::<serde_json::Map<_, _>>();
                let _ = app.emit(
                    "delayBatchProgress",
                    json!({ "group": group, "results": snapshot, "done": false }),
                );
            }
            Ok::<(), String>(())
        }
    });

    let results_all = futures_util::future::join_all(futures).await;
    // join_all 里的错误不打断批次，但告知调用方失败过一次
    let _had_error = results_all.iter().any(|r| r.is_err());

    // 第一轮超时的节点再测一次：刚启动 / 刚换网络时，内核的 DNS、出站连接还没热起来，
    // 第一轮常有一批节点（包括当前节点）误判超时，过几秒再测就正常。两次都超时才算超时。
    let failed: Vec<String> = results
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(n, _)| n.clone())
        .collect();
    if should_retry_failed(failed.len(), names_len) {
        let retries = failed.into_iter().map(|name| {
            let results = results.clone();
            let test_url = test_url_owned.clone();
            let providers = providers.clone();
            async move {
                let _guard = delay_sem().acquire().await.map_err(|e| e.to_string())?;
                let provider = providers.get(&name).cloned();
                let single = proxy_delay_request(&name, test_url.clone(), timeout, provider).await;
                let delay = single
                    .as_ref()
                    .ok()
                    .and_then(|v| v.get("delay"))
                    .and_then(|d| d.as_u64())
                    .unwrap_or(0);
                if delay > 0 {
                    results
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(name.clone(), delay);
                    crate::delay_cache::record_proxy_delay(&name, &test_url, &single);
                }
                Ok::<(), String>(())
            }
        });
        let _ = futures_util::future::join_all(retries).await;
    }

    let snapshot = results
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect::<serde_json::Map<_, _>>();
    let _ = app.emit(
        "delayBatchProgress",
        json!({ "group": group, "results": snapshot, "done": true }),
    );

    Ok(Value::Object(snapshot.into_iter().collect()))
}

pub async fn mihomo_upgrade() -> Result<Value, String> {
    http_rt("POST", "/upgrade", None, Duration::from_secs(90)).await
}

pub async fn mihomo_upgrade_ui() -> Result<Value, String> {
    http("POST", "/upgrade/ui", None).await
}

pub async fn mihomo_hot_reload_config<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if !crate::core_manager::has_core_process() {
        log::warn!("Core is not running, restarting core instead of hot reload");
        restart_core_from_app().await?;
        return Ok(());
    }

    // 生成 profile（已迁到 Rust 的 factory）
    let current = crate::factory::generate_profile_impl(app, None, Default::default()).await?;
    let current = current.ok_or_else(|| "generateProfile returned no profile id".to_string())?;

    let diff_work_dir = crate::config::app::get_app_config_impl(app, false)
        .await
        .and_then(|c| {
            c.get("diffWorkDir")
                .and_then(|v| v.as_bool())
                .map(Ok)
                .unwrap_or(Ok(false))
        })
        .unwrap_or(false);

    let config_path = work_config_path(app, diff_work_dir, &current)?;

    let result = http(
        "PUT",
        "/configs?force=true",
        Some(json!({ "path": config_path })),
    )
    .await;
    match result {
        Ok(_) => {}
        Err(e) => {
            if crate::core_manager::has_core_process() {
                return Err(e);
            }
            log::warn!("Core exited before hot reload completed, restarting core");
            restart_core_from_app().await?;
            return Ok(());
        }
    }

    // Gist 同步调度（已迁到 Rust）
    crate::gist::schedule_runtime_config_upload();
    Ok(())
}

pub async fn mihomo_smart_group_weights(group_name: &str) -> Result<Value, String> {
    http(
        "GET",
        &format!("/group/{}/weights", encode_uri_component(group_name)),
        None,
    )
    .await
}

pub async fn mihomo_smart_flush_cache(config_name: Option<String>) -> Result<Value, String> {
    // 与 TS 的 `if (configName)` 一致：空字符串当作未传，走 flush-all 端点。
    match non_empty(config_name) {
        Some(c) => {
            http(
                "POST",
                &format!("/cache/smart/flush/{}", encode_uri_component(&c)),
                None,
            )
            .await
        }
        None => http("POST", "/cache/smart/flush", None).await,
    }
}

// ---------------------------------------------------------------------------
// 状态查询（SysProxyStatus / TunStatus / tray status）
// ---------------------------------------------------------------------------

pub async fn sys_proxy_status<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let cfg = crate::config::app::get_app_config_impl(app, false).await?;
    Ok(cfg
        .get("sysProxy")
        .and_then(|s| s.get("enable"))
        .and_then(|v| v.as_bool())
        == Some(true))
}

pub async fn tun_status<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let cfg = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await?;
    Ok(cfg
        .get("tun")
        .and_then(|t| t.get("enable"))
        .and_then(|v| v.as_bool())
        == Some(true))
}

pub async fn get_tray_icon_status<R: Runtime>(app: &AppHandle<R>) -> Result<Value, String> {
    let (sys, tun) = tokio::try_join!(sys_proxy_status(app), tun_status(app))?;
    Ok(json!({
        "sysProxyEnabled": sys,
        "tunEnabled": tun,
        "status": calculate_tray_icon_status(sys, tun),
    }))
}

// ---------------------------------------------------------------------------
// 节点侧辅助（hasCoreProcess 由 Rust core_manager 承担；getRuntimeConfig 已迁到 Rust）
// ---------------------------------------------------------------------------

pub(crate) async fn restart_core_from_app() -> Result<(), String> {
    match crate::events::latest_app_handle() {
        Some(app) => crate::core_manager::restart_core(app, false).await,
        None => Err("No app handle available for restartCore".into()),
    }
}

/// `getRuntimeConfig()`（factory 的运行时配置）已迁到 Rust。
fn runtime_config() -> Value {
    crate::factory::get_runtime_config()
}

/// 工作目录里的 config.yaml 路径：`diffWorkDir ? work/{profile}/config.yaml : work/config.yaml`。
fn work_config_path<R: Runtime>(
    app: &AppHandle<R>,
    diff_work_dir: bool,
    current: &str,
) -> Result<String, String> {
    let dir = crate::paths::data_dir(app)?;
    let path = if diff_work_dir {
        dir.join("work").join(current).join("config.yaml")
    } else {
        dir.join("work").join("config.yaml")
    };
    Ok(path.to_string_lossy().to_string())
}

// ---------------------------------------------------------------------------
// 事件流（traffic / memory / logs / connections）
// ---------------------------------------------------------------------------

/// 流类型：决定端点与 payload 旁路行为。
pub enum StreamKind {
    Traffic,
    Memory,
    Logs,
    Connections,
}

impl StreamKind {
    fn endpoint(&self, log_level: &str) -> String {
        match self {
            StreamKind::Traffic => "/traffic".to_string(),
            StreamKind::Memory => "/memory".to_string(),
            StreamKind::Logs => format!("/logs?level={log_level}"),
            StreamKind::Connections => "/connections".to_string(),
        }
    }
    fn event_name(&self) -> &'static str {
        match self {
            StreamKind::Traffic => "mihomoTraffic",
            StreamKind::Memory => "mihomoMemory",
            StreamKind::Logs => "mihomoLogs",
            StreamKind::Connections => "mihomoConnections",
        }
    }
}

/// 单个流的状态。
struct StreamState {
    active: AtomicBool,
    generation: AtomicU64,
}

static TRAFFIC_STREAM: StreamState = StreamState {
    active: AtomicBool::new(false),
    generation: AtomicU64::new(0),
};
static MEMORY_STREAM: StreamState = StreamState {
    active: AtomicBool::new(false),
    generation: AtomicU64::new(0),
};
static LOGS_STREAM: StreamState = StreamState {
    active: AtomicBool::new(false),
    generation: AtomicU64::new(0),
};
static CONNECTIONS_STREAM: StreamState = StreamState {
    active: AtomicBool::new(false),
    generation: AtomicU64::new(0),
};

fn stream_state(kind: &StreamKind) -> &'static StreamState {
    match kind {
        StreamKind::Traffic => &TRAFFIC_STREAM,
        StreamKind::Memory => &MEMORY_STREAM,
        StreamKind::Logs => &LOGS_STREAM,
        StreamKind::Connections => &CONNECTIONS_STREAM,
    }
}

fn activate(kind: &StreamKind) -> u64 {
    let s = stream_state(kind);
    s.active.store(true, Ordering::Relaxed);
    s.generation.fetch_add(1, Ordering::SeqCst)
}

fn stop_stream(kind: &StreamKind) {
    let s = stream_state(kind);
    s.active.store(false, Ordering::Relaxed);
    s.generation.fetch_add(1, Ordering::SeqCst);
}

fn is_current(kind: &StreamKind, generation: u64) -> bool {
    let s = stream_state(kind);
    s.active.load(Ordering::Relaxed) && s.generation.load(Ordering::SeqCst) == generation
}

/// 启动一个流（幂等：重复启动只重置 generation，不重复挂新连接）。
/// 后台任务运行，函数立即返回（rust-bridge 调用方不应被无限循环阻塞）。
pub async fn start_stream(kind: StreamKind) {
    activate(&kind);
    let k = clone_kind(&kind);
    tauri::async_runtime::spawn(async move {
        run_stream(k).await;
    });
}

pub fn stop(kind: StreamKind) {
    stop_stream(&kind);
}

async fn run_stream(kind: StreamKind) {
    let s = stream_state(&kind);
    s.generation.fetch_add(1, Ordering::SeqCst);
    let generation = s.generation.load(Ordering::SeqCst);
    s.active.store(true, Ordering::Relaxed);

    // 指数退避 state
    let mut retry = MAX_RETRY;

    loop {
        if !is_current(&kind, generation) {
            return;
        }

        match connect_stream(&kind).await {
            Ok(()) => {
                // 连接正常读写，直到断开
                retry = MAX_RETRY;
            }
            Err(e) => {
                log::debug!("{} stream error: {e}", kind.event_name());
            }
        }

        if !is_current(&kind, generation) {
            return;
        }
        if retry == 0 {
            return;
        }
        // 指数退避：1s,2s,4s,... 最大 30s
        let attempt = MAX_RETRY - retry;
        let delay_ms = (RECONNECT_INTERVAL_MS * 2u64.pow(attempt)).min(RECONNECT_MAX_INTERVAL_MS);
        retry -= 1;
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
    }
}

async fn connect_stream(kind: &StreamKind) -> Result<(), String> {
    let ipc_path = get_mihomo_ipc_path();
    let log_level = match kind {
        StreamKind::Logs => {
            // 取 log-level（缺省 info），对应 TS 的 getControledMihomoConfig()
            get_log_level().await
        }
        _ => "info".to_string(),
    };
    let endpoint = kind.endpoint(&log_level);
    let ws_url = format!("ws://localhost{endpoint}");

    // 建立底层连接：unix socket / named pipe
    let request = build_ws_request(&ws_url);

    #[cfg(unix)]
    let stream = tokio::net::UnixStream::connect(&ipc_path)
        .await
        .map_err(|e| format!("connect {ipc_path}: {e}"))?;

    #[cfg(windows)]
    let stream = {
        use tokio::net::windows::named_pipe::ClientOptions;
        let pipe_name = ipc_path.trim_start_matches(r"\\.\pipe\").to_string();
        ClientOptions::new()
            .open(&pipe_name)
            .map_err(|e| format!("open pipe {pipe_name}: {e}"))?
    };

    let (ws, _resp) = tokio_tungstenite::client_async(request, stream)
        .await
        .map_err(|e| format!("ws handshake: {e}"))?;

    let (mut write, mut read) = ws.split();

    // 读循环
    let generation = stream_state(kind).generation.load(Ordering::SeqCst);
    let event = kind.event_name().to_string();
    let kind2 = clone_kind(kind);

    let read_task = {
        let event = event.clone();
        async move {
            while let Some(msg) = read.next().await {
                match msg {
                    Ok(Message::Text(t)) => {
                        if !is_current(&kind2, generation) {
                            break;
                        }
                        // 界面看不见时不往 WebView 推数据（托盘 tooltip 仍由 Rust 直接更新）。
                        // connections/logs 只有在有 UI 订阅时才推；traffic/memory 在界面可见时推。
                        let should_emit = match kind2 {
                            StreamKind::Connections => crate::events::connections_subscribed(),
                            StreamKind::Logs => crate::events::logs_subscribed(),
                            StreamKind::Traffic | StreamKind::Memory => crate::events::ui_visible(),
                        };
                        if should_emit {
                            emit_event(&kind2, &event, &t);
                        }
                        if matches!(kind2, StreamKind::Traffic) {
                            emit_traffic_tooltip(&t);
                        }
                        // 流量统计常驻：每次连接快照都记增量（与界面是否可见无关）
                        if matches!(kind2, StreamKind::Connections)
                            && let Ok(json) = serde_json::from_str::<Value>(&t)
                        {
                            crate::traffic_stats::on_connections(&json);
                        }
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(e) => {
                        log::debug!("{event} ws read: {e}");
                        break;
                    }
                }
            }
            log::debug!("{event} ws closed");
        }
    };

    // 读直到结束（这里直接 await，连接结束返回 Ok，由 run_stream 处理重连）
    read_task.await;
    let _ = write.close().await;
    Ok(())
}

fn clone_kind(kind: &StreamKind) -> StreamKind {
    match kind {
        StreamKind::Traffic => StreamKind::Traffic,
        StreamKind::Memory => StreamKind::Memory,
        StreamKind::Logs => StreamKind::Logs,
        StreamKind::Connections => StreamKind::Connections,
    }
}

/// 用 tokio-tungstenite 需要的 `http::Request` 拼 WebSocket 握手请求。
fn build_ws_request(ws_url: &str) -> http::Request<()> {
    use http::header::{CONNECTION, HOST, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE};
    // key 需要一个合法的 16 字节 base64，用固定值即可（本地握手）
    http::Request::builder()
        .method("GET")
        .uri(ws_url)
        .header(HOST, "localhost")
        .header(UPGRADE, "websocket")
        .header(CONNECTION, "Upgrade")
        .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .body(())
        .expect("static websocket request")
}

async fn get_log_level() -> String {
    // 直接读 Rust 的 controled mihomo 配置 log-level（缺省 info）。
    if let Some(app) = crate::events::latest_app_handle()
        && let Ok(v) = crate::config::mihomo::get_controled_mihomo_config_impl(&app, false).await
    {
        return v
            .get("log-level")
            .and_then(|l| l.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "info".to_string());
    }
    "info".to_string()
}

fn emit_event(_kind: &StreamKind, event: &str, text: &str) {
    // 解析 JSON；非 JSON 直接忽略（与 TS try/parse catch 一致）
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let app = crate::events::latest_app_handle();
    let Some(app) = app else { return };
    let _ = app.emit(event, json);
}

fn emit_traffic_tooltip(text: &str) {
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let up = json.get("up").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let down = json.get("down").and_then(|v| v.as_f64()).unwrap_or(0.0);
    if !cfg!(target_os = "linux")
        && let Some(app) = crate::events::latest_app_handle()
    {
        crate::tray::set_traffic_tooltip(&app, up, down);
    }
}

/// 生成流量 tooltip 文本，与 TS `mihomoTraffic` 的 `tray.setToolTip` 一致：
/// ↑/↓ 后紧跟 `"{calcTraffic}/s"` 整体左补空格到宽度 9（不是只给数值补）。
pub fn format_traffic_tooltip(up: f64, down: f64) -> String {
    let up_s = format!("{}/s", calc_traffic(up));
    let down_s = format!("{}/s", calc_traffic(down));
    format!("↑{up_s:>9}\n↓{down_s:>9}")
}

// ---------------------------------------------------------------------------
// Tauri 命令（前端 channel 映射）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn mihomo_version_cmd() -> Result<Value, String> {
    mihomo_version().await
}

#[tauri::command]
pub async fn get_mihomo_runtime_config_cmd() -> Result<Value, String> {
    get_mihomo_runtime_config().await
}

#[tauri::command]
pub async fn patch_mihomo_config_cmd(patch: Value) -> Result<(), String> {
    patch_mihomo_config(patch).await
}

#[tauri::command]
pub async fn mihomo_close_connection_cmd(id: String) -> Result<Value, String> {
    mihomo_close_connection(&id).await
}

#[tauri::command]
pub async fn mihomo_close_all_connections_cmd() -> Result<Value, String> {
    mihomo_close_all_connections().await
}

#[tauri::command]
pub async fn mihomo_rules_cmd() -> Result<Value, String> {
    mihomo_rules().await
}

#[tauri::command]
pub async fn mihomo_rules_disable_cmd(rules: Value) -> Result<Value, String> {
    mihomo_rules_disable(rules).await
}

#[tauri::command]
pub async fn mihomo_proxies_cmd() -> Result<Value, String> {
    mihomo_proxies().await
}

#[tauri::command]
pub async fn mihomo_groups_cmd<R: Runtime>(
    app: AppHandle<R>,
    include_hidden: Option<bool>,
) -> Result<Value, String> {
    mihomo_groups(&app, include_hidden.unwrap_or(false)).await
}

#[tauri::command]
pub async fn mihomo_groups_compact_cmd<R: Runtime>(
    app: AppHandle<R>,
    include_hidden: Option<bool>,
) -> Result<Value, String> {
    let groups = mihomo_groups(&app, include_hidden.unwrap_or(false)).await?;
    Ok(project_groups_compact(&groups))
}

#[tauri::command]
pub async fn mihomo_proxy_providers_cmd() -> Result<Value, String> {
    mihomo_proxy_providers().await
}

#[tauri::command]
pub async fn mihomo_update_proxy_providers_cmd(name: String) -> Result<Value, String> {
    mihomo_update_proxy_providers(&name).await
}

#[tauri::command]
pub async fn mihomo_rule_providers_cmd() -> Result<Value, String> {
    mihomo_rule_providers().await
}

#[tauri::command]
pub async fn mihomo_update_rule_providers_cmd(name: String) -> Result<Value, String> {
    mihomo_update_rule_providers(&name).await
}

#[tauri::command]
pub async fn mihomo_change_proxy_cmd(group: String, proxy: String) -> Result<Value, String> {
    mihomo_change_proxy(&group, &proxy).await
}

#[tauri::command]
pub async fn mihomo_unfixed_proxy_cmd(group: String) -> Result<Value, String> {
    mihomo_unfixed_proxy(&group).await
}

#[tauri::command]
pub async fn mihomo_upgrade_geo_cmd() -> Result<Value, String> {
    mihomo_upgrade_geo().await
}

#[tauri::command]
pub async fn mihomo_proxy_delay_cmd<R: Runtime>(
    app: AppHandle<R>,
    proxy: String,
    url: Option<String>,
    provider: Option<String>,
) -> Result<Value, String> {
    mihomo_proxy_delay(&app, &proxy, url, provider).await
}

#[tauri::command]
pub async fn mihomo_group_delay_cmd<R: Runtime>(
    app: AppHandle<R>,
    group: String,
    url: Option<String>,
) -> Result<Value, String> {
    mihomo_group_delay(&app, &group, url).await
}

#[tauri::command]
pub async fn mihomo_group_delay_batch_cmd<R: Runtime>(
    app: AppHandle<R>,
    group: String,
    names: Vec<String>,
    url: Option<String>,
) -> Result<Value, String> {
    mihomo_group_delay_batch(&app, &group, names, url).await
}

#[tauri::command]
pub async fn mihomo_upgrade_cmd() -> Result<Value, String> {
    mihomo_upgrade().await
}

#[tauri::command]
pub async fn mihomo_upgrade_ui_cmd() -> Result<Value, String> {
    mihomo_upgrade_ui().await
}

#[tauri::command]
pub async fn mihomo_hot_reload_config_cmd<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    mihomo_hot_reload_config(&app).await
}

#[tauri::command]
pub async fn mihomo_smart_group_weights_cmd(group_name: String) -> Result<Value, String> {
    mihomo_smart_group_weights(&group_name).await
}

#[tauri::command]
pub async fn mihomo_smart_flush_cache_cmd(config_name: Option<String>) -> Result<Value, String> {
    mihomo_smart_flush_cache(config_name).await
}

#[tauri::command]
pub async fn sys_proxy_status_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    sys_proxy_status(&app).await
}

#[tauri::command]
pub async fn tun_status_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    tun_status(&app).await
}

#[tauri::command]
pub async fn get_tray_icon_status_cmd<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    get_tray_icon_status(&app).await
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_failed_nodes_unless_everything_failed() {
        assert!(!should_retry_failed(0, 94));
        assert!(should_retry_failed(6, 94));
        // 全部超时：网络多半断了，不再白等一轮
        assert!(!should_retry_failed(94, 94));
        // 单测一个节点超时：补测
        assert!(should_retry_failed(1, 1));
    }

    #[test]
    fn batch_delay_uses_provider_for_provider_nodes_only() {
        let groups = json!([
            { "name": "G", "all": [
                { "name": "sub-jp", "provider-name": "sub" },
                { "name": "plain", "provider-name": "" },
                { "name": "DIRECT" }
            ]},
            { "name": "Other", "all": [{ "name": "x", "provider-name": "p2" }] }
        ]);
        let map = provider_map_for_group(&groups, "G");
        assert_eq!(map.get("sub-jp").map(String::as_str), Some("sub"));
        assert!(!map.contains_key("plain"));
        assert!(!map.contains_key("DIRECT"));
        assert!(!map.contains_key("x"));
        assert!(provider_map_for_group(&groups, "missing").is_empty());
    }

    #[test]
    fn empty_provider_and_url_are_treated_as_absent() {
        // 内核给普通节点的 provider-name 是 ""，必须走 /proxies/{name}/delay
        assert_eq!(non_empty(Some(String::new())), None);
        assert_eq!(non_empty(None), None);
        assert_eq!(non_empty(Some("p".into())), Some("p".into()));
    }

    #[test]
    fn encodes_uri_component_like_js() {
        assert_eq!(encode_uri_component("abc"), "abc");
        assert_eq!(encode_uri_component("a b"), "a%20b");
        assert_eq!(encode_uri_component("组"), "%E7%BB%84");
        assert_eq!(encode_uri_component("a/b"), "a%2Fb");
        // 不编码未保留字符（JS encodeURIComponent）
        assert_eq!(encode_uri_component("-_.!~*'()"), "-_.!~*'()");
    }

    #[test]
    fn encodes_query() {
        let q = encode_query(&[
            ("url", "https://a b".to_string()),
            ("timeout", "5000".to_string()),
        ]);
        assert_eq!(q, "url=https%3A%2F%2Fa%20b&timeout=5000");
    }

    #[test]
    fn formats_traffic_like_calc_ts() {
        assert_eq!(calc_traffic(500.0), "500 B");
        assert_eq!(calc_traffic(2048.0), "2.00 KB");
        assert_eq!(calc_traffic(2048.0 * 1024.0), "2.00 MB");
        assert_eq!(calc_traffic(0.0), "0 B");
    }

    #[test]
    fn tray_status_matches_ts() {
        assert_eq!(calculate_tray_icon_status(true, true), "red");
        assert_eq!(calculate_tray_icon_status(true, false), "blue");
        assert_eq!(calculate_tray_icon_status(false, true), "green");
        assert_eq!(calculate_tray_icon_status(false, false), "white");
    }

    #[test]
    fn parses_response_headers() {
        let (status, len, chunked) =
            parse_response_headers("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n").unwrap();
        assert_eq!(status, 200);
        assert_eq!(len, Some(5));
        assert!(!chunked);

        let (_, _, chunked) =
            parse_response_headers("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                .unwrap();
        assert!(chunked);
    }

    #[test]
    fn decodes_chunked_body() {
        // "5\r\nhello\r\n0\r\n\r\n"
        let body = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
        let head_end = find_header_end(body).unwrap();
        let decoded = decode_body(head_end, None, true, body).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "hello");
    }

    #[test]
    fn decodes_content_length_body() {
        let body = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        let head_end = find_header_end(body).unwrap();
        let decoded = decode_body(head_end, Some(5), false, body).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "hello");
    }

    #[test]
    fn traffic_tooltip_pads_the_full_value_per_second_string() {
        // 对照 TS：`(`${calcTraffic(up)}/s`).padStart(9)`，是给 "<值>/s" 整体补空格。
        // 1_234_567 B => "1.18 MB"，"1.18 MB/s" 恰好 9 字符，不加空格。
        assert_eq!(
            format_traffic_tooltip(1_234_567.0, 0.0),
            "↑1.18 MB/s\n↓    0 B/s"
        );
    }

    #[test]
    fn delay_timeout_zero_falls_back_to_default() {
        // 对照 TS `delayTestTimeout || 5000`：0 视为未设置。
        let (_, timeout) = resolve_delay_config(&json!({ "delayTestTimeout": 0 }));
        assert_eq!(timeout, DELAY_DEFAULT_TIMEOUT);

        let (_, timeout) = resolve_delay_config(&json!({ "delayTestTimeout": 3000 }));
        assert_eq!(timeout, 3000);

        // 空字符串 url 回退默认 url
        let (url, _) = resolve_delay_config(&json!({ "delayTestUrl": "" }));
        assert_eq!(url, DELAY_DEFAULT_URL);
    }

    #[test]
    fn smart_flush_empty_name_uses_flush_all() {
        // mihomo_smart_flush_cache 的空字符串走 non_empty，等同 None（flush-all）。
        assert_eq!(non_empty(Some(String::new())), None);
    }

    #[test]
    fn projects_groups_compact_from_fixture() {
        let groups = json!([
            {
                "name": "节点选择",
                "type": "Selector",
                "now": "jp-1",
                "hidden": false,
                "testUrl": "https://a",
                "all": [
                    { "name": "jp-1", "type": "Shadowsocks", "history": [{ "time": "t", "delay": 42 }], "provider-name": "sub", "extra": { "https://a": { "alive": true } } },
                    { "name": "us-1", "type": "Vmess", "history": [{ "time": "t", "delay": 0 }], "provider-name": "", "extra": {} }
                ]
            },
            {
                "name": "香港",
                "type": "UrlTest",
                "now": "hk-1",
                "hidden": true,
                "all": [
                    { "name": "hk-1", "type": "Trojan", "history": [{ "time": "t", "delay": 88 }] },
                    { "name": "hk-group", "type": "Selector", "now": "hk-1", "history": [{ "time": "t", "delay": 10 }] }
                ]
            }
        ]);
        let compact = project_groups_compact(&groups);
        let arr = compact.as_array().unwrap();
        assert_eq!(arr.len(), 2);

        let g = &arr[0];
        assert_eq!(g["name"], "节点选择");
        assert_eq!(g["type"], "Selector");
        assert_eq!(g["now"], "jp-1");
        assert_eq!(g["hidden"], false);
        assert_eq!(g["testUrl"], "https://a");
        let all = g["all"].as_array().unwrap();
        assert_eq!(all.len(), 2);
        // jp-1
        assert_eq!(all[0]["name"], "jp-1");
        assert_eq!(all[0]["delay"], 42);
        assert_eq!(all[0]["providerName"], "sub");
        assert_eq!(all[0]["alive"], true);
        assert!(all[0].get("now").is_none()); // 普通节点无 now
        // us-1 超时 delay 0，alive false，空 provider-name 省略
        assert_eq!(all[1]["delay"], 0);
        assert_eq!(all[1]["alive"], false);
        assert!(all[1].get("providerName").is_none());

        // hidden 组保留；无 testUrl 时不输出该字段
        let g2 = &arr[1];
        assert_eq!(g2["hidden"], true);
        assert!(g2.get("testUrl").is_none());
        let all2 = g2["all"].as_array().unwrap();
        assert_eq!(all2[1]["now"], "hk-1"); // 组节点有 now
    }

    #[test]
    fn batch_progress_throttles_and_forces_final() {
        let t = std::time::Instant::now();
        // 首次放行
        let (should, last) = should_emit_batch_progress(None, t, Duration::from_millis(200), false);
        assert!(should);
        // 200ms 内不再放行
        let (should2, _) = should_emit_batch_progress(
            last,
            t + Duration::from_millis(100),
            Duration::from_millis(200),
            false,
        );
        assert!(!should2);
        // 超过 200ms 放行
        let (should3, _) = should_emit_batch_progress(
            last,
            t + Duration::from_millis(250),
            Duration::from_millis(200),
            false,
        );
        assert!(should3);
        // done 始终放行（即使距上次不足 200ms）
        let (should4, _) = should_emit_batch_progress(
            Some(t),
            t + Duration::from_millis(10),
            Duration::from_millis(200),
            true,
        );
        assert!(should4);
    }
}

// ---------------------------------------------------------------------------
// 真实内核集成测试（headless mihomo + 临时 unix socket）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod real_core_tests {
    use super::*;
    use std::process::{Child, Command};
    use std::time::Duration;

    /// 指向项目根 `extra/sidecar/mihomo` 的内核二进制（不依赖 core_path，后者在 test 二进制
    /// 的 `deps/` 目录下会解析错路径）。
    fn sidecar_mihomo() -> std::path::PathBuf {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest
            .parent()
            .expect("src-tauri 的父目录即项目根")
            .join("extra")
            .join("sidecar")
            .join("mihomo")
    }

    /// 持有一个内核子进程；Drop 时先 SIGINT 再 SIGKILL，保证测试失败也不残留进程。
    struct CoreGuard(Option<Child>);

    impl Drop for CoreGuard {
        fn drop(&mut self) {
            if let Some(child) = self.0.as_mut() {
                #[cfg(unix)]
                {
                    unsafe {
                        libc::kill(child.id() as libc::pid_t, libc::SIGINT);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                    unsafe {
                        libc::kill(child.id() as libc::pid_t, libc::SIGKILL);
                    }
                }
                #[cfg(windows)]
                {
                    let _ = child.kill();
                }
                let _ = child.wait();
            }
        }
    }

    /// 等内核 API 就绪（socket 文件出现即可），最多 10s。
    /// 等内核真正能处理请求：socket 文件出现后内核可能还没开始 accept，只看文件会偶发失败。
    async fn wait_for_socket(sock: &std::path::Path) -> bool {
        for _ in 0..200 {
            if sock.exists() && tokio::net::UnixStream::connect(sock).await.is_ok() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    /// 在 127.0.0.1 上起一个返回 204 的本地 HTTP 服务，返回其端口。
    async fn spawn_204_server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local delay server");
        let port = listener.local_addr().expect("local addr").port();
        tauri::async_runtime::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    continue;
                };
                let mut buf = [0u8; 4096];
                let _ = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf)).await;
                let resp = b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n";
                let _ = sock.write_all(resp).await;
                let _ = sock.shutdown().await;
            }
        });
        port
    }

    /// 通过 WebSocket 连到内核读第一帧文本，返回解析后的 JSON。
    async fn read_first_ws_frame(sock: &str, endpoint: &str) -> Value {
        let url = format!("ws://localhost{endpoint}");
        let request = build_ws_request(&url);
        let stream = tokio::net::UnixStream::connect(sock)
            .await
            .expect("connect unix socket");
        let (ws, _) = tokio_tungstenite::client_async(request, stream)
            .await
            .expect("ws handshake");
        let (mut write, mut read) = ws.split();
        let mut frames = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(msg) = read.next().await {
                if let Ok(Message::Text(t)) = msg {
                    return Some(t.to_string());
                }
            }
            None
        })
        .await
        .ok()
        .flatten();
        let _ = write.close().await;
        frames
            .take()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .expect("stream 里没有 text 帧")
    }

    /// 复现 2026-12-05：上一代内核留下的 socket 文件删不掉（root 拥有）时，
    /// 新内核用同一路径会 `bind: address already in use`；换成新一代路径就能正常启动。
    #[tokio::test(flavor = "multi_thread")]
    async fn real_core_starts_when_previous_socket_is_left_behind() {
        let mihomo = sidecar_mihomo();
        if !mihomo.exists() {
            eprintln!("[integ] 跳过：找不到 {}", mihomo.display());
            return;
        }
        let dir = tempfile::tempdir().expect("create tempdir");
        let start = |sock: &std::path::Path| {
            Command::new(&mihomo)
                .arg("-d")
                .arg(dir.path())
                .arg("-ext-ctl-unix")
                .arg(sock)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn mihomo")
        };
        tokio::fs::write(
            dir.path().join("config.yaml"),
            "mixed-port: 0\nrules:\n  - MATCH,DIRECT\n",
        )
        .await
        .expect("write config");

        // 第 1 代：正常启动后被强杀，socket 文件留在原地（模拟删不掉的残留）
        let gen1 = dir.path().join("party-1.sock");
        let mut first = start(&gen1);
        assert!(wait_for_socket(&gen1).await, "第 1 代内核未就绪");
        let _ = first.kill();
        let _ = first.wait();
        assert!(gen1.exists(), "残留 socket 应该还在");

        // 第 2 代用新路径：必须能起来
        let gen2 = dir.path().join("party-2.sock");
        let second = start(&gen2);
        let _guard = CoreGuard(Some(second));
        assert!(
            wait_for_socket(&gen2).await,
            "换新路径后内核应能启动（旧 socket 残留不应影响）"
        );
    }

    /// 两个真实内核测试共用全局 TEST_IPC_PATH，必须串行。
    static REAL_CORE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test(flavor = "multi_thread")]
    async fn real_mihomo_core_end_to_end() {
        let _serial = REAL_CORE_LOCK.lock().await;
        let mihomo = sidecar_mihomo();
        if !mihomo.exists() {
            eprintln!(
                "[integ] 跳过真实内核集成测试：找不到 {}，请先运行 scripts/prepare.mjs 生成 sidecar",
                mihomo.display()
            );
            return;
        }

        let dir = tempfile::tempdir().expect("create tempdir");
        let sock_path = dir.path().join("api.sock");
        let http_port = spawn_204_server().await;

        let config = format!(
            "mixed-port: 0\nexternal-controller-unix: {sock}\nlog-level: info\nproxies:\n  - name: direct-a\n    type: direct\n  - name: direct-b\n    type: direct\nproxy-groups:\n  - name: select-group\n    type: select\n    proxies: [direct-a, direct-b]\nrules:\n  - MATCH,direct-a\n",
            sock = sock_path.display()
        );
        let config_path = dir.path().join("config.yaml");
        let mut profile: Value = serde_yaml_ng::from_str(&config).unwrap();
        profile["dns"] = serde_json::json!({"enable":false});
        crate::routing::apply(
            &mut profile,
            &serde_json::json!({"route.example":"proxy","lan.example":"bypass"}),
        )
        .unwrap();
        tokio::fs::write(&config_path, serde_yaml_ng::to_string(&profile).unwrap())
            .await
            .expect("write config");

        let child = Command::new(&mihomo)
            .arg("-d")
            .arg(dir.path())
            .arg("-f")
            .arg(&config_path)
            .arg("-ext-ctl-unix")
            .arg(&sock_path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn mihomo");
        let mut _guard = CoreGuard(Some(child));

        if !wait_for_socket(&sock_path).await {
            panic!("内核未在超时内就绪");
        }

        // 指向临时 socket（测试专用覆盖，只影响 mihomo_api 内部）。
        let sock = sock_path.to_string_lossy().to_string();
        *TEST_IPC_PATH.lock().expect("lock ipc override") = Some(sock.clone());

        // 1) version
        let version = mihomo_version().await.expect("version");
        assert_eq!(
            version.get("version").and_then(|v| v.as_str()),
            Some("v1.19.33")
        );

        // 读取真实内核解析后的规则，不能只检查生成的配置文本。
        let loaded = mihomo_rules().await.unwrap();
        let rules = loaded["rules"].as_array().unwrap();
        for (domain, dest) in [
            ("route.example", "select-group"),
            ("lan.example", "DIRECT"),
            ("ts.net", "DIRECT"),
        ] {
            assert!(
                rules
                    .iter()
                    .any(|r| r["payload"] == domain && r["proxy"] == dest),
                "{rules:?}"
            );
        }
        // 2) proxies 形状：含 GLOBAL 与普通节点 / 组
        let proxies = mihomo_proxies().await.expect("proxies");
        let map = proxies.get("proxies").expect("proxies field");
        assert!(map.get("GLOBAL").is_some(), "GLOBAL 必须存在");
        assert!(map.get("direct-a").is_some(), "普通节点 direct-a 必须存在");
        let group = map.get("select-group").expect("group");
        assert!(group.get("all").is_some(), "组必须有 all 字段");
        assert_eq!(group.get("type").and_then(|t| t.as_str()), Some("Selector"));

        // 3) 普通节点测速（provider 为空字符串当作未传）
        let local_url = format!("http://127.0.0.1:{http_port}/");
        let delay = proxy_delay_request("direct-a", local_url.clone(), 3000, Some(String::new()))
            .await
            .expect("proxy delay");
        assert!(
            delay.get("delay").and_then(|d| d.as_u64()).is_some(),
            "delay 必须有数字字段"
        );

        // 4) 组测速
        let gdelay = group_delay_request("select-group", local_url, 3000)
            .await
            .expect("group delay");
        assert!(gdelay.get("direct-a").is_some(), "组 delay 应包含 direct-a");
        assert!(gdelay.get("direct-b").is_some(), "组 delay 应包含 direct-b");

        // 5) 切换节点
        mihomo_change_proxy("select-group", "direct-b")
            .await
            .expect("change proxy");
        let proxies2 = mihomo_proxies().await.expect("proxies after change");
        let now = proxies2["proxies"]["select-group"]["now"]
            .as_str()
            .expect("now field");
        assert_eq!(now, "direct-b", "切换后组 now 应为 direct-b");

        // 6) 流量 / 内存流 payload 字段
        let traffic = read_first_ws_frame(&sock, "/traffic").await;
        for key in ["up", "down", "upTotal", "downTotal"] {
            assert!(traffic.get(key).is_some(), "traffic 应含 {key}");
        }
        let memory = read_first_ws_frame(&sock, "/memory").await;
        for key in ["inuse", "oslimit"] {
            assert!(memory.get(key).is_some(), "memory 应含 {key}");
        }

        // 清理：显式杀掉内核（失败路径由 Drop guard 兜底）。
        if let Some(mut child) = _guard.0.take() {
            #[cfg(unix)]
            {
                unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGINT);
                }
                std::thread::sleep(Duration::from_millis(200));
                unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGKILL);
                }
            }
            #[cfg(windows)]
            {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Ok(mut guard) = TEST_IPC_PATH.lock() {
            *guard = None;
        }
    }

    fn spawn_core(
        mihomo: &std::path::Path,
        dir: &std::path::Path,
        sock: &std::path::Path,
    ) -> CoreGuard {
        let child = Command::new(mihomo)
            .arg("-d")
            .arg(dir)
            .arg("-f")
            .arg(dir.join("config.yaml"))
            .arg("-ext-ctl-unix")
            .arg(sock)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn mihomo");
        CoreGuard(Some(child))
    }

    /// 内核重启会清空测速历史：通过真实 API 测速后重启内核，节点列表里仍要有延迟。
    #[tokio::test(flavor = "multi_thread")]
    async fn real_core_delay_survives_core_restart() {
        let _serial = REAL_CORE_LOCK.lock().await;
        let mihomo = sidecar_mihomo();
        if !mihomo.exists() {
            eprintln!("[integ] 跳过：找不到 {}", mihomo.display());
            return;
        }
        let dir = tempfile::tempdir().expect("create tempdir");
        let sock_path = dir.path().join("api.sock");
        let http_port = spawn_204_server().await;
        let config = format!(
            "mixed-port: 0\nexternal-controller-unix: {sock}\nproxies:\n  - name: keep-a\n    type: direct\nproxy-groups:\n  - name: keep-group\n    type: select\n    proxies: [keep-a]\nrules:\n  - MATCH,keep-a\n",
            sock = sock_path.display()
        );
        tokio::fs::write(dir.path().join("config.yaml"), config)
            .await
            .expect("write config");

        let mut first = spawn_core(&mihomo, dir.path(), &sock_path);
        assert!(wait_for_socket(&sock_path).await, "内核未就绪");
        let sock = sock_path.to_string_lossy().to_string();
        *TEST_IPC_PATH.lock().expect("lock") = Some(sock.clone());

        // 走与界面相同的记录路径
        let url = format!("http://127.0.0.1:{http_port}/keep");
        let result = proxy_delay_request("keep-a", url.clone(), 3000, None).await;
        assert!(result.is_ok(), "测速失败: {result:?}");
        crate::delay_cache::record_proxy_delay("keep-a", &url, &result);

        // 重启内核：旧进程退出、socket 删除后重新拉起
        if let Some(mut c) = first.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(&sock_path);
        let _second = spawn_core(&mihomo, dir.path(), &sock_path);
        assert!(wait_for_socket(&sock_path).await, "重启后内核未就绪");

        let raw = http("GET", "/proxies/keep-a", None)
            .await
            .expect("raw proxy");
        assert_eq!(
            raw["history"].as_array().map(|a| a.len()),
            Some(0),
            "前提：内核重启后自身历史为空"
        );

        let proxies = mihomo_proxies().await.expect("proxies");
        let node = &proxies["proxies"]["keep-a"];
        assert!(
            node["history"][0]["delay"].as_u64().is_some_and(|d| d > 0),
            "重启后节点列表应补回延迟: {node}"
        );
        assert!(
            node["extra"][&url]["history"][0]["delay"]
                .as_u64()
                .is_some()
        );

        if let Ok(mut guard) = TEST_IPC_PATH.lock() {
            *guard = None;
        }
    }
}

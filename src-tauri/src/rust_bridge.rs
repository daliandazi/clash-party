//! Rust → node-backend 的反向通道（阶段 4）。
//!
//! Rust 在 127.0.0.1 上起一个只接受本机连接的 HTTP 服务（随机端口 + 随机 token），
//! 经环境变量 `RUST_BRIDGE_PORT`、`RUST_BRIDGE_TOKEN` 传给 node-backend。node 侧
//! `rust-bridge.ts` 调 `POST /invoke/{command}`（header `X-Bridge-Token` 带 token）。
//! 这样 Node 内部调用 `triggerSysProxy` 等系统状态操作时统一走 Rust 实现，保证同一
//! 时刻只有一份实现在改系统状态。

use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Runtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// 绑定 127.0.0.1 的 host-port；port == 0 表示让 OS 分配。
const HOST: &str = "127.0.0.1";
/// 请求上限：bridge 只传几个参数，1 MiB 足够，防止异常请求占满内存。
const MAX_REQUEST_BYTES: usize = 1 << 20;

/// 生成随机 token（16 字节 hex）。
fn generate_token() -> String {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        // getrandom 不可用（极少见）时回退到时间戳，仍能保证基本隔离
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

/// 启动反向 HTTP server，返回 (port, token)。
pub async fn start<R: Runtime>(app: AppHandle<R>) -> Result<(u16, String), String> {
    let token = generate_token();
    let listener = TcpListener::bind((HOST, 0))
        .await
        .map_err(|e| format!("bind rust-bridge: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();

    let token_for_server = token.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, addr)) = listener.accept().await else {
                continue;
            };
            // 只接受本机连接
            if !addr.ip().is_loopback() {
                let _ = stream.shutdown().await;
                continue;
            }
            let token_for_check = token_for_server.clone();
            let app_for_dispatch = app.clone();
            tokio::spawn(async move {
                if let Err(e) =
                    handle_connection(&mut stream, &token_for_check, &app_for_dispatch).await
                {
                    log::warn!("rust-bridge error: {e}");
                }
            });
        }
    });

    log::info!("rust-bridge listening on {HOST}:{port}");
    Ok((port, token))
}

async fn handle_connection<R: Runtime>(
    stream: &mut tokio::net::TcpStream,
    token: &str,
    app: &AppHandle<R>,
) -> Result<(), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let total = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("read: {e}"))?;
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_REQUEST_BYTES {
                return Err("request too large".to_string());
            }
            // 读到 \r\n\r\n 后请求头结束；再读 Content-Length 指定的 body。
            if let Some(header_end) = find_header_end(&buf) {
                let body_len = content_length(&buf[..header_end]);
                if buf.len() >= header_end + 4 + body_len {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|_| "request read timed out".to_string())?;
    total?;

    let header_end =
        find_header_end(&buf).ok_or_else(|| "malformed request (no header end)".to_string())?;
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let (method, path) = parse_request_line(&head)?;

    // token 校验
    let provided_token = header_value(&head, "x-bridge-token");
    if provided_token.as_deref() != Some(token) {
        log::warn!("rust-bridge rejected request with bad token");
        return respond(stream, 403, "Forbidden").await;
    }

    if method != "POST" {
        return respond(stream, 405, "Method Not Allowed").await;
    }

    // 路径形式 /invoke/{command}
    let Some(command) = path.strip_prefix("/invoke/") else {
        return respond(stream, 404, "Not Found").await;
    };
    let command = command.trim_end_matches('/');

    let body = &buf[header_end + 4..];
    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(body).unwrap_or(Value::Null)
    };

    match dispatch(app, command, args).await {
        Ok(result) => {
            let body = serde_json::json!({ "result": result }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .await
                .map_err(|e| format!("write: {e}"))?;
        }
        Err(e) => {
            let body = serde_json::json!({ "invokeError": e }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .await
                .map_err(|e| format!("write: {e}"))?;
        }
    }
    let _ = stream.shutdown().await;
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_request_line(text: &str) -> Result<(String, String), String> {
    let first_line = text.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    Ok((method, path))
}

fn content_length(headers: &[u8]) -> usize {
    header_value(&String::from_utf8_lossy(headers), "content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
}

fn header_value(headers: &str, name: &str) -> Option<String> {
    let name_lower = name.to_ascii_lowercase();
    for line in headers.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().to_ascii_lowercase() == name_lower
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

/// 取全局 AppHandle（core_manager 用具体 Wry 类型）。
fn app_handle() -> Result<tauri::AppHandle, String> {
    crate::events::latest_app_handle().ok_or_else(|| "No app handle available".to_string())
}

async fn respond(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    reason: &str,
) -> Result<(), String> {
    let body = "{}\n".to_string();
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream
        .write_all(response.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let _ = stream.shutdown().await;
    Ok(())
}

/// 分发给具体 Rust 实现。
async fn dispatch<R: Runtime>(
    app: &AppHandle<R>,
    command: &str,
    args: Value,
) -> Result<Value, String> {
    log::debug!("rust-bridge invoke {command} {args}");
    let args = match args.as_array() {
        Some(a) => a,
        None => return Err("args must be an array".to_string()),
    };
    match command {
        "trigger_sys_proxy" => {
            let enable = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let force = args.get(1).and_then(|a| a.as_bool()).unwrap_or(false);
            // 退出清理会传 helperTimeout（ms），必须有界，否则会卡住 node 的退出
            let helper_timeout = args
                .get(2)
                .and_then(|a| a.as_u64())
                .map(std::time::Duration::from_millis);
            let data_dir = crate::paths::data_dir(app)?;
            crate::sysproxy::trigger_sys_proxy(data_dir, enable, force, helper_timeout).await?;
            Ok(Value::Null)
        }
        "start_pac_server" => {
            let data_dir = crate::paths::data_dir(app)?;
            crate::pac::start(&data_dir).await?;
            Ok(Value::Null)
        }
        "stop_pac_server" => {
            crate::pac::stop();
            Ok(Value::Null)
        }
        // ---- L1 配置层 ----
        "get_app_config" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::config::app::get_app_config_impl(app, force).await
        }
        "patch_app_config" => {
            let patch = args.first().cloned().unwrap_or(Value::Null);
            crate::config::app::patch_app_config_impl(app, patch).await?;
            Ok(Value::Null)
        }
        "get_controled_mihomo_config" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::config::mihomo::get_controled_mihomo_config_impl(app, force).await
        }
        "patch_controled_mihomo_config" => {
            let patch = args.first().cloned().unwrap_or(Value::Null);
            crate::config::mihomo::patch_controled_mihomo_config_impl(app, patch).await?;
            Ok(Value::Null)
        }
        "set_controled_mihomo_ports" => {
            let ports = args.first().cloned().unwrap_or(Value::Null);
            crate::config::mihomo::set_controled_mihomo_ports_impl(app, ports).await?;
            Ok(Value::Null)
        }
        "get_profile_config" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::config::profile::get_profile_config_impl(app, force).await
        }
        "set_profile_config" => {
            let config = args.first().cloned().unwrap_or(Value::Null);
            crate::config::profile::set_profile_config_impl(app, config).await?;
            Ok(Value::Null)
        }
        "get_profile_item" => {
            let id = args.first().and_then(|a| a.as_str()).map(|s| s.to_string());
            crate::config::profile::get_profile_item_impl(app, id).await
        }
        "get_current_profile_item" => {
            crate::config::profile::get_current_profile_item_impl(app).await
        }
        "update_profile_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::profile::update_profile_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "remove_profile_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "profile id missing".to_string())?
                .to_string();
            crate::config::profile::remove_profile_item_impl(app, id).await?;
            Ok(Value::Null)
        }
        // ---- L1 part D：远程订阅 / changeCurrentProfile / convertMrsRuleset / 插件 profile ----
        "create_profile" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::profile::create_profile_impl(app, item).await
        }
        "add_profile_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::profile::add_profile_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "set_profile_str" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "profile id missing".to_string())?
                .to_string();
            let content = args
                .get(1)
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            crate::config::profile::set_profile_str_impl(app, id, content).await?;
            Ok(Value::Null)
        }
        "change_current_profile" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "profile id missing".to_string())?
                .to_string();
            crate::config::profile::change_current_profile_impl(app, id).await?;
            Ok(Value::Null)
        }
        "convert_mrs_ruleset" => {
            let file_path = args
                .first()
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            let behavior = args
                .get(1)
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            Ok(Value::String(
                crate::config::profile::convert_mrs_ruleset_impl(app, file_path, behavior).await?,
            ))
        }
        "upsert_plugin_profile" => {
            let meta = args.first().cloned().unwrap_or(Value::Null);
            let content = args
                .get(1)
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            crate::config::profile::upsert_plugin_profile_impl(app, meta, content).await?;
            Ok(Value::Null)
        }
        "remove_plugin_profile_content" => {
            let profile_id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "profile id missing".to_string())?
                .to_string();
            crate::config::profile::remove_plugin_profile_content_impl(app, profile_id).await?;
            Ok(Value::Null)
        }
        "create_override" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::overrides::create_override_impl(app, item).await
        }
        "get_override_config" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::config::overrides::get_override_config_impl(app, force).await
        }
        "set_override_config" => {
            let config = args.first().cloned().unwrap_or(Value::Null);
            crate::config::overrides::set_override_config_impl(app, config).await?;
            Ok(Value::Null)
        }
        "get_override_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "override id missing".to_string())?
                .to_string();
            crate::config::overrides::get_override_item_impl(app, id)
                .await
                .map(|v| v.unwrap_or(Value::Null))
        }
        "update_override_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::overrides::update_override_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "add_override_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::overrides::add_override_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "remove_override_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "override id missing".to_string())?
                .to_string();
            crate::config::overrides::remove_override_item_impl(app, id).await?;
            Ok(Value::Null)
        }
        "get_plugin_config" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::config::plugin::get_plugin_config_impl(app, force).await
        }
        "get_plugin_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "plugin id missing".to_string())?
                .to_string();
            crate::config::plugin::get_plugin_item_impl(app, id)
                .await
                .map(|v| v.unwrap_or(Value::Null))
        }
        "add_plugin_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::plugin::add_plugin_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "update_plugin_item" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::config::plugin::update_plugin_item_impl(app, item).await?;
            Ok(Value::Null)
        }
        "patch_plugin_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "plugin id missing".to_string())?
                .to_string();
            let patch = args.get(1).cloned().unwrap_or(Value::Null);
            crate::config::plugin::patch_plugin_item_impl(app, id, patch).await?;
            Ok(Value::Null)
        }
        "remove_plugin_item" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "plugin id missing".to_string())?
                .to_string();
            crate::config::plugin::remove_plugin_item_impl(app, id).await?;
            Ok(Value::Null)
        }
        // ---- L1 part C：factory 与 smart override ----
        "generate_profile" => {
            let pending = args.first().cloned().unwrap_or(Value::Null);
            let options = args.get(1).cloned().unwrap_or(Value::Null);
            let opts = crate::factory::parse_options(options);
            crate::factory::generate_profile_impl(app, Some(pending), opts)
                .await
                .map(|id| id.map(Value::String).unwrap_or(Value::Null))
        }
        "get_runtime_config" => Ok(crate::factory::get_runtime_config()),
        "get_runtime_config_str" => Ok(Value::String(crate::factory::get_runtime_config_str())),
        "create_smart_override" => {
            crate::config::smart_override::create_smart_override_impl(app).await?;
            Ok(Value::Null)
        }
        "remove_smart_override" => {
            crate::config::smart_override::remove_smart_override_impl(app).await?;
            Ok(Value::Null)
        }
        "manage_smart_override" => {
            crate::config::smart_override::manage_smart_override_impl(app).await?;
            Ok(Value::Null)
        }
        "is_smart_override_exists" => Ok(Value::Bool(
            crate::config::smart_override::is_smart_override_exists_impl(app).await?,
        )),
        // ---- L1 part B：mihomo API 与事件流 ----
        "mihomo_version" => crate::mihomo_api::mihomo_version().await,
        "get_mihomo_runtime_config" => crate::mihomo_api::get_mihomo_runtime_config().await,
        "patch_mihomo_config" => {
            let patch = args.first().cloned().unwrap_or(Value::Null);
            crate::mihomo_api::patch_mihomo_config(patch).await?;
            Ok(Value::Null)
        }
        "mihomo_close_connection" => {
            let id = args.first().and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_close_connection(id).await
        }
        "mihomo_close_all_connections" => crate::mihomo_api::mihomo_close_all_connections().await,
        "mihomo_rules" => crate::mihomo_api::mihomo_rules().await,
        "mihomo_rules_disable" => {
            let rules = args.first().cloned().unwrap_or(Value::Null);
            crate::mihomo_api::mihomo_rules_disable(rules).await
        }
        "mihomo_proxies" => crate::mihomo_api::mihomo_proxies().await,
        "mihomo_groups" => {
            let include_hidden = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::mihomo_api::mihomo_groups(app, include_hidden).await
        }
        "mihomo_proxy_providers" => crate::mihomo_api::mihomo_proxy_providers().await,
        "mihomo_update_proxy_providers" => {
            let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_update_proxy_providers(name).await
        }
        "mihomo_rule_providers" => crate::mihomo_api::mihomo_rule_providers().await,
        "mihomo_update_rule_providers" => {
            let name = args.first().and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_update_rule_providers(name).await
        }
        "mihomo_change_proxy" => {
            let group = args.first().and_then(|a| a.as_str()).unwrap_or("");
            let proxy = args.get(1).and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_change_proxy(group, proxy).await
        }
        "mihomo_unfixed_proxy" => {
            let group = args.first().and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_unfixed_proxy(group).await
        }
        "mihomo_upgrade_geo" => crate::mihomo_api::mihomo_upgrade_geo().await,
        "mihomo_proxy_delay" => {
            let proxy = args.first().and_then(|a| a.as_str()).unwrap_or("");
            let url = args.get(1).and_then(|a| a.as_str()).map(|s| s.to_string());
            let provider = args.get(2).and_then(|a| a.as_str()).map(|s| s.to_string());
            crate::mihomo_api::mihomo_proxy_delay(app, proxy, url, provider).await
        }
        "mihomo_group_delay" => {
            let group = args.first().and_then(|a| a.as_str()).unwrap_or("");
            let url = args.get(1).and_then(|a| a.as_str()).map(|s| s.to_string());
            crate::mihomo_api::mihomo_group_delay(app, group, url).await
        }
        "mihomo_upgrade" => crate::mihomo_api::mihomo_upgrade().await,
        "mihomo_upgrade_ui" => crate::mihomo_api::mihomo_upgrade_ui().await,
        "mihomo_hot_reload_config" => {
            crate::mihomo_api::mihomo_hot_reload_config(app).await?;
            Ok(Value::Null)
        }
        "mihomo_smart_group_weights" => {
            let group = args.first().and_then(|a| a.as_str()).unwrap_or("");
            crate::mihomo_api::mihomo_smart_group_weights(group).await
        }
        "mihomo_smart_flush_cache" => {
            let config_name = args.first().and_then(|a| a.as_str()).map(|s| s.to_string());
            crate::mihomo_api::mihomo_smart_flush_cache(config_name).await
        }
        "mihomo_http" => crate::mihomo_api::bridge_http_request(args.to_vec()).await,
        "sys_proxy_status" => Ok(Value::Bool(crate::mihomo_api::sys_proxy_status(app).await?)),
        "tun_status" => Ok(Value::Bool(crate::mihomo_api::tun_status(app).await?)),
        "get_tray_icon_status" => crate::mihomo_api::get_tray_icon_status(app).await,
        "start_mihomo_traffic" => {
            crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Traffic).await;
            Ok(Value::Null)
        }
        "stop_mihomo_traffic" => {
            crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Traffic);
            Ok(Value::Null)
        }
        "start_mihomo_memory" => {
            crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Memory).await;
            Ok(Value::Null)
        }
        "stop_mihomo_memory" => {
            crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Memory);
            Ok(Value::Null)
        }
        "start_mihomo_logs" => {
            crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Logs).await;
            Ok(Value::Null)
        }
        "stop_mihomo_logs" => {
            crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Logs);
            Ok(Value::Null)
        }
        "start_mihomo_connections" => {
            crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Connections).await;
            Ok(Value::Null)
        }
        "stop_mihomo_connections" => {
            crate::mihomo_api::stop(crate::mihomo_api::StreamKind::Connections);
            Ok(Value::Null)
        }
        // ---- L2 part A：内核进程管理 ----
        "has_core_process" => Ok(Value::Bool(crate::core_manager::has_core_process())),
        "restart_core" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let h = app_handle()?;
            crate::core_manager::restart_core(h, force).await?;
            Ok(Value::Null)
        }
        "stop_core" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let h = app_handle()?;
            crate::core_manager::stop_core(h, force).await?;
            Ok(Value::Null)
        }
        "stop_core_for_exit" => {
            let h = app_handle()?;
            crate::core_manager::stop_core_for_exit(h).await?;
            Ok(Value::Null)
        }
        "start_core" => {
            let detached = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let skip_stop = args.get(1).and_then(|a| a.as_bool()).unwrap_or(false);
            let h = app_handle()?;
            crate::core_manager::start_core(h, detached, skip_stop).await?;
            Ok(Value::Null)
        }
        "start_core_for_startup" => {
            let h = app_handle()?;
            crate::core_manager::start_core_for_startup(h).await?;
            Ok(Value::Null)
        }
        "quit_without_core" => {
            let h = app_handle()?;
            crate::core_manager::quit_without_core(h).await;
            Ok(Value::Null)
        }
        "keep_core_alive" => {
            let h = app_handle()?;
            Ok(Value::Bool(crate::core_manager::keep_core_alive(h).await))
        }
        "check_profile_config" => {
            let config_path = args
                .first()
                .and_then(|a| a.as_str())
                .ok_or_else(|| "config_path missing".to_string())?;
            let core = args.get(1).and_then(|a| a.as_str()).unwrap_or("mihomo");
            let age_secret_key = args.get(2).and_then(|a| a.as_str()).unwrap_or("");
            let data_dir = crate::paths::data_dir(app)?;
            crate::core_manager::check_profile_config(
                &data_dir,
                std::path::Path::new(config_path),
                core,
                age_secret_key,
            )
            .await?;
            Ok(Value::Null)
        }
        "trigger_sys_proxy_checked" => {
            let enable = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::sysproxy::trigger_sys_proxy_checked(app.clone(), enable).await?;
            Ok(Value::Null)
        }
        "get_mihomo_ipc_path" => Ok(Value::String(crate::core_process::get_mihomo_ipc_path())),
        "verify_process_owner" => {
            let pid = args
                .first()
                .and_then(|a| a.as_u64())
                .map(|v| v as u32)
                .ok_or_else(|| "pid missing".to_string())?;
            let names: Vec<&str> = args
                .get(1)
                .and_then(|a| a.as_array())
                .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>())
                .unwrap_or_default();
            let owned = crate::core_process::verify_process_owner(pid, &names).await;
            Ok(Value::Bool(owned))
        }
        // ---- L2 part B：开机启动 / 权限 / SSID / DNS ----
        "check_auto_run" => {
            let h = app_handle()?;
            Ok(Value::Bool(crate::autorun::check_auto_run(&h).await?))
        }
        "enable_auto_run" => {
            let h = app_handle()?;
            crate::autorun::enable_auto_run(&h).await?;
            Ok(Value::Null)
        }
        "disable_auto_run" => {
            let h = app_handle()?;
            crate::autorun::disable_auto_run(&h).await?;
            Ok(Value::Null)
        }
        "check_admin_privileges" => Ok(Value::Bool(crate::admin::check_admin_privileges().await?)),
        "prime_admin_privileges_cache" => {
            let v = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            crate::admin::prime_admin_privileges_cache(v);
            Ok(Value::Null)
        }
        "init_admin_status" => {
            crate::permissions::init_admin_status().await;
            Ok(Value::Null)
        }
        "get_session_admin_status" => {
            Ok(Value::Bool(crate::permissions::get_session_admin_status()))
        }
        "check_mihomo_core_permissions" => {
            let h = app_handle()?;
            Ok(Value::Bool(
                crate::permissions::check_mihomo_core_permissions(&h).await?,
            ))
        }
        "check_high_privilege_core" => {
            let h = app_handle()?;
            Ok(Value::Bool(
                crate::permissions::check_high_privilege_core(&h).await?,
            ))
        }
        "grant_tun_permissions" => {
            let h = app_handle()?;
            crate::permissions::grant_tun_permissions(&h).await?;
            Ok(Value::Null)
        }
        "restart_as_admin" => {
            let for_tun = args.first().and_then(|a| a.as_bool()).unwrap_or(true);
            let h = app_handle()?;
            crate::permissions::restart_as_admin(h, for_tun).await?;
            Ok(Value::Null)
        }
        "request_tun_permissions" => {
            let h = app_handle()?;
            crate::permissions::request_tun_permissions(h).await?;
            Ok(Value::Null)
        }
        "show_tun_permission_dialog" => {
            let h = app_handle()?;
            Ok(Value::Bool(
                crate::permissions::show_tun_permission_dialog(&h).await?,
            ))
        }
        "show_error_dialog" => {
            let title = args
                .first()
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            let message = args
                .get(1)
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            let h = app_handle()?;
            crate::permissions::show_error_dialog(&h, title, message).await?;
            Ok(Value::Null)
        }
        "check_tun_permissions" => {
            let h = app_handle()?;
            Ok(Value::Bool(
                crate::permissions::check_tun_permissions(&h).await?,
            ))
        }
        "manual_grant_core_permition" => {
            let h = app_handle()?;
            crate::permissions::manual_grant_core_permition(&h).await?;
            Ok(Value::Null)
        }
        "get_default_device" => Ok(Value::String(crate::dns::get_default_device().await?)),
        "set_public_dns" => {
            let h = app_handle()?;
            crate::dns::set_public_dns(h).await?;
            Ok(Value::Null)
        }
        "recover_dns" => {
            let force = args.first().and_then(|a| a.as_bool()).unwrap_or(false);
            let timeout = args
                .get(1)
                .and_then(|a| a.as_u64())
                .map(Duration::from_millis);
            let h = app_handle()?;
            crate::dns::recover_dns(h, force, timeout).await?;
            Ok(Value::Null)
        }
        "get_current_ssid" => Ok(crate::ssid::get_current_ssid()
            .await
            .map(Value::String)
            .unwrap_or(Value::Null)),
        "start_ssid_check" => {
            let h = app_handle()?;
            crate::ssid::start_ssid_check(h).await;
            Ok(Value::Null)
        }
        "stop_ssid_check" => {
            crate::ssid::stop_ssid_check();
            Ok(Value::Null)
        }
        "open_uwp_tool" => {
            let h = app_handle()?;
            crate::misc::open_uwp_tool(&h).await?;
            Ok(Value::Null)
        }
        "setup_firewall" => {
            let h = app_handle()?;
            crate::misc::setup_firewall(&h).await?;
            Ok(Value::Null)
        }
        // ---- L3 part A：订阅定时更新 / 自动切换 ----
        "add_profile_updater" => {
            let item = args.first().cloned().unwrap_or(Value::Null);
            crate::profile_updater::add_profile_updater(item);
            Ok(Value::Null)
        }
        "remove_profile_updater" => {
            let id = args
                .first()
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            crate::profile_updater::remove_profile_updater(&id);
            Ok(Value::Null)
        }
        "get_auto_proxy_switch_state" => Ok(crate::auto_proxy_switch::service().get_state().await),
        "restart_auto_proxy_switch" => {
            let svc = crate::auto_proxy_switch::service();
            svc.restart().await
        }
        "run_auto_proxy_switch_check" => {
            let reason = args
                .first()
                .and_then(|a| a.as_str())
                .unwrap_or("manual")
                .to_string();
            let svc = crate::auto_proxy_switch::service();
            svc.run_check(&reason).await
        }
        _ => Err(format!("unknown rust bridge command: {command}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_header_end() {
        assert_eq!(
            find_header_end(b"GET / HTTP/1.1\r\nHost: x\r\n\r\nbody"),
            Some(23)
        );
        assert_eq!(find_header_end(b"no end"), None);
    }

    #[test]
    fn parses_request_line() {
        let (method, path) = parse_request_line("POST /invoke/x HTTP/1.1\r\nA: b\r\n\r\n").unwrap();
        assert_eq!(method, "POST");
        assert_eq!(path, "/invoke/x");
    }

    #[test]
    fn reads_headers_and_content_length() {
        let headers = "Host: x\r\nX-Bridge-Token: abc\r\nContent-Length: 5\r\n";
        assert_eq!(
            header_value(headers, "X-Bridge-Token").as_deref(),
            Some("abc")
        );
        assert_eq!(
            header_value(headers, "content-length").as_deref(),
            Some("5")
        );
        assert_eq!(content_length(headers.as_bytes()), 5);
    }

    #[test]
    fn generates_nonempty_hex_token() {
        let t = generate_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
    }
}

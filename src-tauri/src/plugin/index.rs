//! 插件编排（preview/install/login/update/remove/patch），语义对照
//! `src/main/resolve/plugin/index.ts`。配置、profile、网络、钥匙串分别下沉到
//! `config::{plugin,profile,app,mihomo}`、`http_client`、`vault` 等模块。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::backoff::compute_backoff;
use super::constants::MAX_PLUGIN_FILE_BYTES;
use super::descriptor::{PluginDescriptor, parse_descriptor};
use super::device::generate_device;
use super::discovery::discover_gateway;
use super::gateway::{
    DeviceCred, EnrollBody, GatewayNet, GatewayTarget, enroll, fetch_config, revoke,
};
use super::oauth::{CLIENT_ID, browser_login};
use super::remote::fetch_remote_plugin;
use super::vault::{
    KeyringProvider, VaultReadResult, ensure_vault_writable, has_vault_material, read_vault,
    remove_vault, write_vault,
};

const DEFAULT_PLUGIN_INTERVAL_MIN: i64 = 1440; // 24h

fn notify_renderer<R: Runtime>(app: &AppHandle<R>) {
    crate::events::notify(app, "pluginConfigUpdated");
    crate::events::notify(app, "profileConfigUpdated");
}

/// 网络选项：订阅超时 + 按需走本地 mixed-port 代理。
async fn net_opts<R: Runtime>(
    app: &AppHandle<R>,
    item: Option<&Value>,
) -> Result<GatewayNet, String> {
    let app_cfg = crate::config::app::get_app_config_value(app, false).await?;
    let subscription_timeout = app_cfg
        .get("subscriptionTimeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(30000);
    let global_use_proxy = app_cfg
        .get("pluginUseProxy")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let use_proxy = match item
        .and_then(|i| i.get("useProxy"))
        .and_then(|v| v.as_bool())
    {
        Some(p) => p,
        None => global_use_proxy,
    };
    if !use_proxy {
        return Ok(GatewayNet {
            timeout: subscription_timeout,
            proxy: None,
        });
    }
    let mihomo = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await?;
    let port = mihomo
        .get("mixed-port")
        .and_then(|v| v.as_u64())
        .unwrap_or(7890) as u16;
    Ok(GatewayNet {
        timeout: subscription_timeout,
        proxy: Some(("127.0.0.1".to_string(), port)),
    })
}

/// `readDescriptor`：base64 解码 + 大小上限 + 解析。
fn read_descriptor(file_bytes_b64: &str) -> Result<PluginDescriptor, String> {
    let decoded =
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, file_bytes_b64)
            .map_err(|_| "Invalid plugin file".to_string())?;
    if decoded.len() > MAX_PLUGIN_FILE_BYTES {
        return Err("Plugin file too large".to_string());
    }
    let text = String::from_utf8(decoded).map_err(|_| "Invalid plugin file".to_string())?;
    parse_descriptor(&text)
}

/// `previewPlugin`。
async fn preview_plugin_impl(file_bytes_b64: &str) -> Result<Value, String> {
    let d = read_descriptor(file_bytes_b64)?;
    let mut out = serde_json::Map::new();
    out.insert("name".to_string(), Value::String(d.provider_name));
    if let Some(icon) = d.provider_icon {
        out.insert("icon".to_string(), Value::String(icon));
    }
    if let Some(site) = d.provider_site {
        out.insert("site".to_string(), Value::String(site));
    }
    out.insert("loginUrl".to_string(), Value::String(d.login_url));
    out.insert("spec".to_string(), Value::String(d.spec));
    Ok(Value::Object(out))
}

/// `installPlugin`：建 needs-login 记录（无 profileId、不联网）。
async fn install_plugin_impl<R: Runtime>(
    app: &AppHandle<R>,
    file_bytes_b64: &str,
) -> Result<Value, String> {
    let d = read_descriptor(file_bytes_b64)?;
    let app_cfg = crate::config::app::get_app_config_value(app, false).await?;
    let plugin_use_proxy = app_cfg
        .get("pluginUseProxy")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let now = now_ms();
    let mut record = serde_json::Map::new();
    record.insert(
        "id".to_string(),
        Value::String(uuid::Uuid::new_v4().to_string()),
    );
    record.insert("name".to_string(), Value::String(d.provider_name));
    if let Some(icon) = d.provider_icon {
        record.insert("icon".to_string(), Value::String(icon));
    }
    if let Some(site) = d.provider_site {
        record.insert("site".to_string(), Value::String(site));
    }
    record.insert("loginUrl".to_string(), Value::String(d.login_url));
    record.insert("spec".to_string(), Value::String(d.spec));
    record.insert(
        "status".to_string(),
        Value::String("needs-login".to_string()),
    );
    record.insert(
        "interval".to_string(),
        Value::from(DEFAULT_PLUGIN_INTERVAL_MIN),
    );
    record.insert("autoUpdate".to_string(), Value::Bool(true));
    record.insert("useProxy".to_string(), Value::Bool(plugin_use_proxy));
    record.insert("created".to_string(), Value::from(now));
    record.insert("updated".to_string(), Value::from(now));
    let record = Value::Object(record);
    crate::config::plugin::add_plugin_item_impl(app, record.clone()).await?;
    notify_renderer(app);
    Ok(record)
}

/// `installRemotePlugin`：下载远程 `.cpx` 后安装。
/// 供 deeplink（`handleDeepLink` → install-plugin）迁移时使用；本任务暂未接 deeplink 前端通道。
#[allow(dead_code)]
async fn install_remote_plugin_impl<R: Runtime>(
    app: &AppHandle<R>,
    url: &str,
) -> Result<Value, String> {
    let app_cfg = crate::config::app::get_app_config_value(app, false).await?;
    let timeout = app_cfg
        .get("subscriptionTimeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(30000);
    let plugin_use_proxy = app_cfg
        .get("pluginUseProxy")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mihomo = crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await?;
    let mixed_port = mihomo
        .get("mixed-port")
        .and_then(|v| v.as_u64())
        .unwrap_or(7890) as u16;
    let b64 = fetch_remote_plugin(url, timeout, plugin_use_proxy, mixed_port).await?;
    install_plugin_impl(app, &b64).await
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `finishLogin`：写订阅 profile + 回填 profileId + 置 active + 清失败状态。
async fn finish_login<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    record: &Value,
    content: &str,
) -> Result<(), String> {
    let profile_id = record
        .get("profileId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let name = record.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let interval = record
        .get("interval")
        .and_then(|v| v.as_i64())
        .unwrap_or(DEFAULT_PLUGIN_INTERVAL_MIN);
    let auto_update = record
        .get("autoUpdate")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    crate::config::profile::upsert_plugin_profile_impl(
        app,
        serde_json::json!({
            "profileId": profile_id,
            "pluginId": id,
            "name": name,
            "interval": interval,
            "autoUpdate": auto_update,
        }),
        content.to_string(),
    )
    .await?;
    let mut updated = record.clone();
    updated["profileId"] = Value::String(profile_id);
    updated["status"] = Value::String("active".to_string());
    updated["updated"] = Value::from(now_ms());
    updated["failureCount"] = Value::from(0);
    updated["lastUpdateErrorType"] = Value::Null;
    updated["lastUpdateErrorAt"] = Value::Null;
    updated["nextRetryAt"] = Value::Null;
    crate::config::plugin::update_plugin_item_impl(app, updated).await?;
    notify_renderer(app);
    Ok(())
}

/// `sanitizeLoginError`：脱敏登录错误，避免网关 host / DNS / TLS 细节经 IPC 泄露。
/// 对照 TS `sanitizeLoginError`：任何 `GatewayError`（Display 为 `"{kind}: {message}"`）中
/// `revoked` → REVOKED，其余 kind（retired/unreachable/transient）→ NETWORK，
/// 非 GatewayError → FAILED。
fn sanitize_login_error(e: String) -> String {
    if e.starts_with("revoked:") {
        "PLUGIN_LOGIN_REVOKED".to_string()
    } else if e.starts_with("retired:")
        || e.starts_with("unreachable:")
        || e.starts_with("transient:")
    {
        "PLUGIN_LOGIN_NETWORK".to_string()
    } else {
        "PLUGIN_LOGIN_FAILED".to_string()
    }
}

/// `runLogin`：首次登录与重新登录同一入口（底层错误经 sanitize 脱敏）。
async fn run_login<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), String> {
    let record = match crate::config::plugin::get_plugin_item_impl(app, id.to_string()).await? {
        Some(r) => r,
        None => return Err("Plugin not found".to_string()),
    };
    let net = net_opts(app, Some(&record)).await?;
    let data_dir = crate::paths::data_dir(app)?;

    let existing = match read_vault(&data_dir, id).await {
        VaultReadResult::Ok { vault } => Some(vault),
        VaultReadResult::Unavailable => return Err("VAULT_UNAVAILABLE".to_string()),
        VaultReadResult::Missing | VaultReadResult::Invalid => None,
    };

    let status = record.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(existing_vault) = existing.as_ref()
        && status == "needs-login"
    {
        // 孤儿设备复用：仅 needs-login + 已有 vault 时才重拉，不重新 enroll。
        match fetch_with_rediscovery(app, id, &record, existing_vault, &net).await {
            Ok(content) => {
                finish_login(app, id, &record, &content).await?;
                return Ok(());
            }
            Err(e) => {
                if !is_revoked(&e) {
                    return Err(e);
                }
                // 孤儿设备已被吊销 → 丢弃旧 vault，落到全新浏览器登录
                let _ = remove_vault(&data_dir, id).await;
            }
        }
    }

    // 预检钥匙串可用，再打开 OAuth 与 enroll。
    if ensure_vault_writable(&KeyringProvider).is_err() {
        return Err("VAULT_UNAVAILABLE".to_string());
    }

    let wk = discover_gateway(
        record
            .get("loginUrl")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        &super::discovery::DiscoverOpts {
            timeout: net.timeout,
            proxy: net.proxy.clone(),
        },
    )
    .await?;
    let target = GatewayTarget {
        gateway: wk.gateway,
        endpoints: wk.endpoints,
    };
    let dev = generate_device()?;
    let oauth = browser_login(
        app,
        record
            .get("loginUrl")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    )
    .await?;
    enroll(
        &target,
        &EnrollBody {
            code: oauth.code,
            code_verifier: oauth.verifier,
            redirect_uri: oauth.redirect_uri,
            client_id: CLIENT_ID.to_string(),
            device_pub_key: dev.pub_key_b64.clone(),
            device_id: dev.device_id.clone(),
        },
        &net,
    )
    .await
    .map_err(|e| e.to_string())?;

    let new_vault = serde_json::json!({
        "devicePrivKey": dev.priv_key_b64,
        "deviceId": dev.device_id,
        "gateway": {
            "gateway": target.gateway,
            "endpoints": {
                "enroll": target.endpoints.enroll,
                "challenge": target.endpoints.challenge,
                "config": target.endpoints.config,
                "revoke": target.endpoints.revoke,
            }
        }
    });
    if let Err(e) = write_vault(&data_dir, id, &new_vault).await {
        // enroll 成功但凭据无法持久化 → 立即用内存密钥回收设备，避免重复消耗设备额度。
        let cred = DeviceCred {
            device_id: dev.device_id.clone(),
            priv_key_b64: dev.priv_key_b64.clone(),
        };
        let _ = revoke(&target, &cred, &net).await;
        return Err(e);
    }
    let content = fetch_config(
        &target,
        &DeviceCred {
            device_id: dev.device_id,
            priv_key_b64: dev.priv_key_b64,
        },
        &net,
    )
    .await
    .map_err(|e| e.to_string())?;
    finish_login(app, id, &record, &content).await?;
    Ok(())
}

fn is_revoked(e: &str) -> bool {
    e.contains("revoked")
}

/// `loginPlugin`：对外脱敏。
async fn login_plugin_impl<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), String> {
    match run_login(app, id).await {
        Ok(()) => Ok(()),
        Err(e) => Err(sanitize_login_error(e)),
    }
}

/// `withGatewayRediscovery`：缓存网关 retired/unreachable 时用 loginUrl 重新发现并重试一次。
async fn with_gateway_rediscovery<R: Runtime, T>(
    app: &AppHandle<R>,
    id: &str,
    login_url: &str,
    vault: &Value,
    net: &GatewayNet,
    op: impl Fn(
        GatewayTarget,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send>>,
) -> Result<T, String> {
    let target = target_from_vault(vault)?;
    match op(target.clone()).await {
        Ok(v) => Ok(v),
        Err(e) => {
            if is_retired_or_unreachable(&e) {
                let wk = discover_gateway(
                    login_url,
                    &super::discovery::DiscoverOpts {
                        timeout: net.timeout,
                        proxy: net.proxy.clone(),
                    },
                )
                .await?;
                let new_target = GatewayTarget {
                    gateway: wk.gateway,
                    endpoints: wk.endpoints,
                };
                let data_dir = crate::paths::data_dir(app)?;
                let mut merged = vault.clone();
                merged["gateway"]["gateway"] = Value::String(new_target.gateway.clone());
                merged["gateway"]["endpoints"] = serde_json::json!({
                    "enroll": new_target.endpoints.enroll,
                    "challenge": new_target.endpoints.challenge,
                    "config": new_target.endpoints.config,
                    "revoke": new_target.endpoints.revoke,
                });
                let _ = write_vault(&data_dir, id, &merged).await;
                op(new_target).await
            } else {
                Err(e)
            }
        }
    }
}

fn is_retired_or_unreachable(e: &str) -> bool {
    e.contains("retired") || e.contains("unreachable")
}

fn target_from_vault(vault: &Value) -> Result<GatewayTarget, String> {
    let g = vault
        .get("gateway")
        .ok_or_else(|| "vault missing gateway".to_string())?;
    let gateway = g
        .get("gateway")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "vault missing gateway origin".to_string())?
        .to_string();
    let e = g
        .get("endpoints")
        .ok_or_else(|| "vault missing endpoints".to_string())?;
    Ok(GatewayTarget {
        gateway,
        endpoints: gateway_endpoints_from_value(e)?,
    })
}

fn gateway_endpoints_from_value(e: &Value) -> Result<super::gateway::GatewayEndpoints, String> {
    Ok(super::gateway::GatewayEndpoints {
        enroll: e
            .get("enroll")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        challenge: e
            .get("challenge")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        config: e
            .get("config")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        revoke: e
            .get("revoke")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

async fn fetch_with_rediscovery<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    record: &Value,
    vault: &Value,
    net: &GatewayNet,
) -> Result<String, String> {
    let login_url = record
        .get("loginUrl")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cred = DeviceCred {
        device_id: vault
            .get("deviceId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        priv_key_b64: vault
            .get("devicePrivKey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    };
    with_gateway_rediscovery(app, id, login_url, vault, net, |target| {
        let cred = cred.clone();
        let net = net.clone();
        let fut: std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<String, String>> + Send>,
        > = Box::pin(async move {
            fetch_config(&target, &cred, &net)
                .await
                .map_err(|e| e.to_string())
        });
        fut
    })
    .await
}

async fn record_transient_update_failure<R: Runtime>(
    app: &AppHandle<R>,
    record: &Value,
) -> Result<(), String> {
    let now = now_ms();
    let failure_count = record
        .get("failureCount")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        + 1;
    let backoff = compute_backoff(failure_count as u32, now, rand_f64());
    let mut updated = record.clone();
    updated["lastUpdateErrorType"] = Value::String("transient".to_string());
    updated["lastUpdateErrorAt"] = Value::from(now);
    updated["failureCount"] = Value::from(failure_count);
    updated["nextRetryAt"] = Value::from(backoff.next_retry_at);
    crate::config::plugin::update_plugin_item_impl(app, updated).await
}

fn rand_f64() -> f64 {
    // 从 bytes 派生 [0,1] 抖动因子；无需密码强度。
    let mut buf = [0u8; 8];
    if getrandom::getrandom(&mut buf).is_err() {
        return 0.0;
    }
    let v = u64::from_le_bytes(buf);
    (v >> 11) as f64 / (1u64 << 53) as f64
}

/// `updatePluginProfile`：签名静默拉取订阅。
pub(crate) async fn update_plugin_profile_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    force: bool,
) -> Result<(), String> {
    let Some(record) = crate::config::plugin::get_plugin_item_impl(app, id.to_string()).await?
    else {
        return Ok(());
    };
    let status = record.get("status").and_then(|v| v.as_str()).unwrap_or("");
    if status == "needs-login" || status == "needs-reauth" {
        return Ok(());
    }
    // active/needs-reauth 必须有 profileId；损坏/迁移异常时标 needs-reauth。
    if record.get("profileId").and_then(|v| v.as_str()).is_none() {
        let mut updated = record.clone();
        updated["status"] = Value::String("needs-reauth".to_string());
        updated["updated"] = Value::from(now_ms());
        updated["nextRetryAt"] = Value::Null;
        crate::config::plugin::update_plugin_item_impl(app, updated).await?;
        notify_renderer(app);
        return Ok(());
    }
    if !force
        && let Some(next) = record.get("nextRetryAt").and_then(|v| v.as_i64())
        && now_ms() < next
    {
        return Ok(());
    }
    let data_dir = crate::paths::data_dir(app)?;
    let vault = match read_vault(&data_dir, id).await {
        VaultReadResult::Unavailable => {
            record_transient_update_failure(app, &record).await?;
            notify_renderer(app);
            return Ok(());
        }
        VaultReadResult::Ok { vault } => vault,
        VaultReadResult::Missing | VaultReadResult::Invalid => {
            // 缺失/非法 → needs-reauth
            let mut updated = record.clone();
            updated["status"] = Value::String("needs-reauth".to_string());
            updated["updated"] = Value::from(now_ms());
            updated["nextRetryAt"] = Value::Null;
            crate::config::plugin::update_plugin_item_impl(app, updated).await?;
            notify_renderer(app);
            return Ok(());
        }
    };
    let net = net_opts(app, Some(&record)).await?;
    match fetch_with_rediscovery(app, id, &record, &vault, &net).await {
        Ok(content) => {
            let profile_id = record
                .get("profileId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let name = record.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let interval = record
                .get("interval")
                .and_then(|v| v.as_i64())
                .unwrap_or(DEFAULT_PLUGIN_INTERVAL_MIN);
            let auto_update = record
                .get("autoUpdate")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            crate::config::profile::upsert_plugin_profile_impl(
                app,
                serde_json::json!({
                    "profileId": profile_id,
                    "pluginId": id,
                    "name": name,
                    "interval": interval,
                    "autoUpdate": auto_update,
                }),
                content,
            )
            .await?;
            let mut updated = record.clone();
            updated["status"] = Value::String("active".to_string());
            updated["updated"] = Value::from(now_ms());
            updated["failureCount"] = Value::from(0);
            updated["lastUpdateErrorType"] = Value::Null;
            updated["lastUpdateErrorAt"] = Value::Null;
            updated["nextRetryAt"] = Value::Null;
            crate::config::plugin::update_plugin_item_impl(app, updated).await?;
        }
        Err(e) => {
            let now = now_ms();
            if is_revoked(&e) {
                let mut updated = record.clone();
                updated["status"] = Value::String("needs-reauth".to_string());
                updated["lastUpdateErrorType"] = Value::String("auth".to_string());
                updated["lastUpdateErrorAt"] = Value::from(now);
                updated["nextRetryAt"] = Value::Null;
                crate::config::plugin::update_plugin_item_impl(app, updated).await?;
            } else {
                record_transient_update_failure(app, &record).await?;
            }
        }
    }
    notify_renderer(app);
    Ok(())
}

/// `auditPluginVault`：仅 active 且材料缺失时标 needs-reauth。
pub(crate) async fn audit_plugin_vault_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
) -> Result<(), String> {
    let Some(record) = crate::config::plugin::get_plugin_item_impl(app, id.to_string()).await?
    else {
        return Ok(());
    };
    if record.get("status").and_then(|v| v.as_str()) != Some("active") {
        return Ok(());
    }
    let data_dir = crate::paths::data_dir(app)?;
    if has_vault_material(&data_dir, id) {
        return Ok(());
    }
    let mut updated = record.clone();
    updated["status"] = Value::String("needs-reauth".to_string());
    updated["updated"] = Value::from(now_ms());
    updated["nextRetryAt"] = Value::Null;
    crate::config::plugin::update_plugin_item_impl(app, updated).await?;
    notify_renderer(app);
    Ok(())
}

/// `revokePluginDevice`：best-effort 通知服务端解绑设备（失败不抛）。
pub(crate) async fn revoke_plugin_device_impl<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let data_dir = match crate::paths::data_dir(app) {
        Ok(d) => d,
        Err(_) => return,
    };
    let vault = match read_vault(&data_dir, id).await {
        VaultReadResult::Ok { vault } => vault,
        _ => return,
    };
    let record = crate::config::plugin::get_plugin_item_impl(app, id.to_string())
        .await
        .ok()
        .flatten();
    let cred = DeviceCred {
        device_id: vault
            .get("deviceId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        priv_key_b64: vault
            .get("devicePrivKey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    };
    let net = match net_opts(app, record.as_ref()).await {
        Ok(n) => n,
        Err(_) => return,
    };
    let login_url = record
        .as_ref()
        .and_then(|r| r.get("loginUrl"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let do_revoke = |target: GatewayTarget| {
        let cred = cred.clone();
        let net = net.clone();
        let fut: std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> =
            Box::pin(async move {
                revoke(&target, &cred, &net)
                    .await
                    .map_err(|e| e.to_string())
            });
        fut
    };
    let _ = if !login_url.is_empty() {
        with_gateway_rediscovery(app, id, login_url, &vault, &net, do_revoke).await
    } else {
        let target = match target_from_vault(&vault) {
            Ok(t) => t,
            Err(_) => return,
        };
        do_revoke(target).await
    };
}

/// `removePlugin`：先 revoke（需 vault）→ 删 vault → 删 profile 内容 → 删记录。
async fn remove_plugin_impl<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), String> {
    let record = crate::config::plugin::get_plugin_item_impl(app, id.to_string()).await?;
    revoke_plugin_device_impl(app, id).await;
    let data_dir = crate::paths::data_dir(app)?;
    let _ = remove_vault(&data_dir, id).await;
    if let Some(pid) = record
        .as_ref()
        .and_then(|r| r.get("profileId"))
        .and_then(|v| v.as_str())
    {
        crate::config::profile::remove_plugin_profile_content_impl(app, pid.to_string()).await?;
    }
    crate::config::plugin::remove_plugin_item_impl(app, id.to_string()).await?;
    notify_renderer(app);
    Ok(())
}

/// `patchPluginItem`。
async fn patch_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    patch: Value,
) -> Result<(), String> {
    crate::config::plugin::patch_plugin_item_impl(app, id.to_string(), patch).await?;
    notify_renderer(app);
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri 命令（对应前端 channel）
// ---------------------------------------------------------------------------

/// `previewPlugin` channel。
#[tauri::command]
pub async fn preview_plugin(file_bytes_b64: String) -> Result<Value, String> {
    preview_plugin_impl(&file_bytes_b64).await
}

/// `installPlugin` channel。
#[tauri::command]
pub async fn install_plugin<R: Runtime>(
    app: AppHandle<R>,
    file_bytes_b64: String,
) -> Result<Value, String> {
    install_plugin_impl(&app, &file_bytes_b64).await
}

/// `loginPlugin` channel。
#[tauri::command]
pub async fn login_plugin<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    login_plugin_impl(&app, &id).await
}

/// `removePlugin` channel。
#[tauri::command]
pub async fn remove_plugin<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    remove_plugin_impl(&app, &id).await
}

/// `updatePluginProfile` channel。
#[tauri::command]
pub async fn update_plugin_profile<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    force: Option<bool>,
) -> Result<(), String> {
    update_plugin_profile_impl(&app, &id, force.unwrap_or(false)).await
}

/// `patchPluginItem` channel（前端 Partial<IPluginItem> patch）。
#[tauri::command]
pub async fn resolve_patch_plugin_item<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    patch: Value,
) -> Result<(), String> {
    patch_plugin_item_impl(&app, &id, patch).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_maps_error_kinds() {
        assert_eq!(
            sanitize_login_error("revoked: device revoked".into()),
            "PLUGIN_LOGIN_REVOKED"
        );
        // 任何非 revoked 的 GatewayError（retired/unreachable/transient）都映射为 NETWORK。
        assert_eq!(
            sanitize_login_error("transient: gateway status 500".into()),
            "PLUGIN_LOGIN_NETWORK"
        );
        assert_eq!(
            sanitize_login_error("unreachable: ENOTFOUND".into()),
            "PLUGIN_LOGIN_NETWORK"
        );
        assert_eq!(
            sanitize_login_error("retired: gateway retired".into()),
            "PLUGIN_LOGIN_NETWORK"
        );
        // 非 GatewayError（如 vault 不可用）映射为 FAILED。
        assert_eq!(
            sanitize_login_error("VAULT_UNAVAILABLE".into()),
            "PLUGIN_LOGIN_FAILED"
        );
    }

    #[test]
    fn read_descriptor_rejects_oversize() {
        // 1MB + 1 字节会被 base64 解码后拦截
        let big = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            vec![b'a'; MAX_PLUGIN_FILE_BYTES + 1],
        );
        assert_eq!(read_descriptor(&big).unwrap_err(), "Plugin file too large");
    }

    #[test]
    fn read_descriptor_rejects_non_utf8_and_bad_json() {
        let bad = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            [0xff, 0xfe, 0xfd],
        );
        assert!(read_descriptor(&bad).is_err());
    }

    #[test]
    fn preview_returns_subset_shape() {
        // 纯逻辑：用合法描述符 bytes 验证（描述符解析已在 descriptor.rs 单测）
        let file = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            b"{\"magic\":\"CPXF\",\"v\":2,\"spec\":\"cpx-plugin/2\",\"loginUrl\":\"https://p.xx.com/o\",\"provider\":{\"name\":\"X\"}}",
        );
        let d = read_descriptor(&file).unwrap();
        assert_eq!(d.provider_name, "X");
        assert_eq!(d.login_url, "https://p.xx.com/o");
    }
}

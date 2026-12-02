//! `mihomo.yaml`：getControledMihomoConfig / patchControledMihomoConfig。
//! 语义对照 `src/main/config/controledMihomo.ts`。
//!
//! 副作用（patchMihomoConfig / startMihomoLogs 已迁到 Rust 的 mihomo_api；
//! generateProfile 已迁到 factory；scheduleRuntimeConfigUpload 仍走 node_client）。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{
    deep_merge_defaults, emit_controled_mihomo_config_updated, mihomo_store, node_invoke,
    store_and_write,
};
use crate::paths::{data_dir, data_dir_join};
use crate::template;

const PORT_FIELDS: [&str; 5] = [
    "mixed-port",
    "socks-port",
    "port",
    "redir-port",
    "tproxy-port",
];

fn clone_default_controled_mihomo_config() -> Value {
    template::default_controled_mihomo_config(crate::config::platform())
}

fn clone_default_dns() -> Value {
    clone_default_controled_mihomo_config()["dns"].clone()
}

fn clone_default_sniffer() -> Value {
    clone_default_controled_mihomo_config()["sniffer"].clone()
}

/// `mihomo.yaml` 路径（data_dir/mihomo.yaml）。
fn mihomo_path(dir: &std::path::Path) -> std::path::PathBuf {
    data_dir_join(dir, "mihomo.yaml")
}

/// 清理端口字段中的 NaN，恢复默认值。
/// YAML 的 `.nan` / `.NaN` 会被 serde_yaml_ng 解析为 null 或字符串，
/// 这里统一把非数字/NaN 的端口恢复为默认值。
fn sanitize_ports(config: &mut Value) {
    let defaults = clone_default_controled_mihomo_config();
    for field in PORT_FIELDS {
        let is_valid_number = config
            .get(field)
            .and_then(|v| v.as_f64())
            .map(|n| n.is_finite())
            .unwrap_or(false);
        if !is_valid_number && let Some(d) = defaults.get(field) {
            config[field] = d.clone();
        }
    }
}

/// `getControledMihomoConfig` 核心逻辑（供 tauri 命令与 rust-bridge 共用）。
pub async fn get_controled_mihomo_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    force: bool,
) -> Result<Value, String> {
    let _ = force;
    let dir = data_dir(app)?;
    let path = mihomo_path(&dir);
    let value = if path.exists() {
        let data = super::read_to_string(&path)?;
        let parsed = super::yaml_parse_or(&data, clone_default_controled_mihomo_config());
        deep_merge_defaults(clone_default_controled_mihomo_config(), &parsed)
    } else {
        let defaults = clone_default_controled_mihomo_config();
        // 首次创建时写盘
        store_and_write(mihomo_store(), &path, defaults.clone()).await?;
        defaults
    };

    // 清理 NaN 端口
    let mut value = value;
    sanitize_ports(&mut value);
    Ok(value)
}

/// `getControledMihomoConfig` channel。
#[tauri::command]
pub async fn get_controled_mihomo_config<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<Value, String> {
    get_controled_mihomo_config_impl(&app, force.unwrap_or(false)).await
}

/// 读 `config.yaml` 的 controlDns/controlSniff/controlDnsBeforePause，缺省与 TS 一致。
async fn read_control_flags(app: &AppHandle<impl Runtime>) -> (bool, bool, Option<bool>) {
    let cfg = super::app::get_app_config_value(app, false)
        .await
        .unwrap_or_else(|_| template::default_config());
    let control_dns = cfg
        .get("controlDns")
        .and_then(|v| v.as_bool())
        .unwrap_or(template::DEFAULT_CONTROL_DNS);
    let control_sniff = cfg
        .get("controlSniff")
        .and_then(|v| v.as_bool())
        .unwrap_or(template::DEFAULT_CONTROL_SNIFF);
    let control_dns_before_pause = cfg.get("controlDnsBeforePause").and_then(|v| v.as_bool());
    (control_dns, control_sniff, control_dns_before_pause)
}

/// `patchControledMihomoConfig` 核心逻辑。
pub async fn patch_controled_mihomo_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    patch: Value,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = mihomo_path(&dir);

    let (control_dns, control_sniff, control_dns_before_pause) = read_control_flags(app).await;

    // 当前配置：未缓存时读盘
    let current = {
        let mut guard = mihomo_store().cache.lock().await;
        if guard.is_none() {
            if path.exists() {
                let data = super::read_to_string(&path).unwrap_or_default();
                let parsed = super::yaml_parse_or(&data, clone_default_controled_mihomo_config());
                *guard = Some(deep_merge_defaults(
                    clone_default_controled_mihomo_config(),
                    &parsed,
                ));
            } else {
                *guard = Some(clone_default_controled_mihomo_config());
            }
        }
        guard
            .clone()
            .unwrap_or_else(clone_default_controled_mihomo_config)
    };

    let mut next = current;
    let mut next_patch = patch.clone();

    // 过滤端口字段中的 NaN：TS 会 delete 这些键
    if let Some(obj) = next_patch.as_object_mut() {
        let keys_to_remove: Vec<String> = PORT_FIELDS
            .iter()
            .filter(|f| {
                obj.get(**f)
                    .and_then(|v| v.as_f64())
                    .map(|n| !n.is_finite())
                    .unwrap_or(false)
            })
            .map(|s| s.to_string())
            .collect();
        for k in keys_to_remove {
            obj.remove(&k);
        }
    }

    // restore-dns-after-direct：direct -> rule/global 时恢复 controlDnsBeforePause
    let mut restore_dns_state = false;
    let current_mode = next
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let new_mode = next_patch.get("mode").and_then(|v| v.as_str());
    if current_mode == "direct"
        && matches!(new_mode, Some(m) if m != "direct")
        && control_dns_before_pause.is_some()
    {
        restore_dns_state = true;
    }

    // hosts 整体替换（TS：if nextPatch.hosts 直接赋值）
    if let Some(hosts) = next_patch.get("hosts").cloned() {
        next["hosts"] = hosts;
    }

    // dns nameserver-policy 替换
    let replace_nameserver_policy = next_patch
        .get("dns")
        .and_then(|d| d.as_object())
        .map(|o| o.contains_key("nameserver-policy"))
        .unwrap_or(false);

    crate::merge::deep_merge(&mut next, &next_patch, false);

    if replace_nameserver_policy {
        let np = next_patch
            .get("dns")
            .and_then(|d| d.get("nameserver-policy"))
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default()));
        if !next.get("dns").map(|d| d.is_object()).unwrap_or(false) {
            next["dns"] = Value::Object(Default::default());
        }
        next["dns"]["nameserver-policy"] = np;
    }

    // 控制系统对 DNS / sniff 的默认字段补全
    if control_dns {
        if !next.get("dns").map(|d| d.is_object()).unwrap_or(false) {
            next["dns"] = Value::Object(Default::default());
        }
        let default_dns = clone_default_dns();
        crate::merge::deep_merge(&mut next["dns"], &default_dns, false);
    }
    if control_sniff && !next.get("sniffer").map(|d| d.is_object()).unwrap_or(false) {
        next["sniffer"] = clone_default_sniffer();
    }

    // 生成 profile（已迁到 Rust 的 factory）
    crate::factory::generate_profile_impl(app, Some(next.clone()), Default::default())
        .await
        .map_err(|e| format!("generateProfile: {e}"))?;

    store_and_write(mihomo_store(), &path, next).await?;

    if restore_dns_state {
        let control_dns_before_pause = control_dns_before_pause.unwrap_or(false);
        super::app::patch_app_config_impl(
            app,
            serde_json::json!({"controlDns": control_dns_before_pause, "controlDnsBeforePause": Value::Null}),
        )
        .await?;
    }

    // 热更新内核（副作用已迁到 Rust 的 mihomo_api），失败不影响主流程
    let _ = crate::mihomo_api::patch_mihomo_config(next_patch.clone()).await;

    // log-level 改变时重连日志流
    if next_patch.get("log-level").is_some() {
        crate::mihomo_api::start_stream(crate::mihomo_api::StreamKind::Logs).await;
    }

    // Gist 同步调度（副作用走 Node）
    let _ = node_invoke("scheduleRuntimeConfigUpload", serde_json::json!([])).await;

    emit_controled_mihomo_config_updated(app);
    Ok(())
}

/// `patchControledMihomoConfig` channel。
#[tauri::command]
pub async fn patch_controled_mihomo_config<R: Runtime>(
    app: AppHandle<R>,
    patch: Value,
) -> Result<(), String> {
    patch_controled_mihomo_config_impl(&app, patch).await
}

/// `setControledMihomoPorts` 核心逻辑。
pub async fn set_controled_mihomo_ports_impl<R: Runtime>(
    app: &AppHandle<R>,
    ports: Value,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = mihomo_path(&dir);
    let current = {
        let mut guard = mihomo_store().cache.lock().await;
        if guard.is_none() {
            if path.exists() {
                let data = super::read_to_string(&path).unwrap_or_default();
                let parsed = super::yaml_parse_or(&data, clone_default_controled_mihomo_config());
                *guard = Some(deep_merge_defaults(
                    clone_default_controled_mihomo_config(),
                    &parsed,
                ));
            } else {
                *guard = Some(clone_default_controled_mihomo_config());
            }
        }
        guard
            .clone()
            .unwrap_or_else(clone_default_controled_mihomo_config)
    };
    let mut next = current;
    crate::merge::deep_merge(&mut next, &ports, false);
    store_and_write(mihomo_store(), &path, next).await
}

/// `setControledMihomoPorts` channel（不生成 profile、不热更新）。
#[tauri::command]
pub async fn set_controled_mihomo_ports<R: Runtime>(
    app: AppHandle<R>,
    ports: Value,
) -> Result<(), String> {
    set_controled_mihomo_ports_impl(&app, ports).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_nan_and_string_ports_to_defaults() {
        let mut config = serde_json::json!({
            "mixed-port": 7890,
            "socks-port": "nan",
            "port": null,
            "redir-port": 100,
            "tproxy-port": 200
        });
        sanitize_ports(&mut config);
        assert_eq!(config["mixed-port"], 7890);
        // nan/string/null 恢复默认
        assert_eq!(config["socks-port"], template::MIHOMO_SOCKS_PORT);
        assert_eq!(config["port"], template::MIHOMO_HTTP_PORT);
        assert_eq!(config["redir-port"], 100);
        assert_eq!(config["tproxy-port"], 200);
    }
}

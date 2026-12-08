//! `config.yaml`：getAppConfig / patchAppConfig，语义对照 `src/main/config/app.ts`。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{app_store, emit_app_config_updated, load_cached, store_and_write};
use crate::paths::{app_config_path, data_dir};
use crate::{merge, template};

const DEFAULT_MIN_MAX_LOG_FILE_SIZE_MB: u64 = 1;
const DEFAULT_MAX_LOG_FILE_SIZE_MB: u64 = 10;

/// `logFile.ts` 的 `normalizeMaxLogFileSizeMB`。
/// TS 用 `Number(value)` 做强制转换（含 `Number(null)===0`、`Number("")===0`、
/// `Number("12")===12`、`Number(true)===1` 等），这里对齐同样的语义。
pub fn normalize_max_log_file_size_mb(value: &Value) -> Value {
    let num = js_number_coerce(value);
    match num {
        Some(n) if n.is_finite() => {
            let floor = n.floor() as u64;
            let v = std::cmp::max(DEFAULT_MIN_MAX_LOG_FILE_SIZE_MB, floor);
            Value::from(v)
        }
        _ => Value::from(DEFAULT_MAX_LOG_FILE_SIZE_MB),
    }
}

/// 近似 JS `Number(value)` 的强制转换（覆盖 JSON 里的常见标量/空数组/空字符串）。
/// 返回 `None` 表示 NaN（非有限数），调用方按默认值回退。
fn js_number_coerce(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.0),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f64>().ok()
            }
        }
        Value::Array(a) => match a.as_slice() {
            [] => Some(0.0),
            [_] => js_number_coerce_primitive(&a[0]),
            _ => None,
        },
        Value::Object(_) => None,
    }
}

/// 数组里的单元素去递归；JS `Number([x])` 等于 `Number(x)`（若 x 又是对象，继续按规则）。
fn js_number_coerce_primitive(value: &Value) -> Option<f64> {
    match value {
        Value::Array(a) if a.len() == 1 => js_number_coerce_primitive(&a[0]),
        Value::Array(_) => None,
        Value::Object(_) => None,
        _ => js_number_coerce(value),
    }
}

fn clone_default_config() -> Value {
    template::default_config()
}

/// 供其它配置模块读取 app config（语言、controlDns 等）。
pub async fn get_app_config_value(
    app: &AppHandle<impl Runtime>,
    force: bool,
) -> Result<Value, String> {
    get_app_config_impl(app, force).await
}

/// 读 config.yaml（带 maxLogFileSize 规范化与默认值深合并），供 tauri 命令与 rust-bridge 共用。
pub async fn get_app_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    force: bool,
) -> Result<Value, String> {
    let dir = data_dir(app)?;
    let path = app_config_path(&dir);
    if force {
        let data = super::read_to_string(&path).unwrap_or_default();
        let parsed = super::yaml_parse_or(&data, clone_default_config());
        let merged = super::deep_merge_defaults(clone_default_config(), &parsed);
        let mut guard = app_store().cache.lock().await;
        *guard = Some(merged);
    }

    // 读缓存（force 时已更新），再补默认值深合并保证字段齐全
    let value = load_cached(app_store(), &path, clone_default_config(), false).await?;
    let mut value = super::deep_merge_defaults(clone_default_config(), &value);
    let normalized = normalize_max_log_file_size_mb(&value["maxLogFileSize"]);
    if value["maxLogFileSize"] != normalized {
        value["maxLogFileSize"] = normalized;
        store_and_write(app_store(), &path, value.clone()).await?;
    }
    // 侧效果：把日志上限 / 内核日志开关推到 logFile 子系统（对照 app.ts 的
    // setGlobalMaxLogFileSizeMB / setCoreLogDisabled）。
    if let Some(mb) = value["maxLogFileSize"].as_u64() {
        crate::core_log::set_global_max_log_file_size_mb(mb as f64);
    }
    crate::core_log::set_core_log_disabled(value["disableCoreLog"] == Value::Bool(true));
    Ok(value)
}

/// `getAppConfig` channel。
#[tauri::command]
pub async fn get_app_config<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<Value, String> {
    get_app_config_impl(&app, force.unwrap_or(false)).await
}

/// `patchAppConfig` 核心逻辑，供 tauri 命令与 rust-bridge 共用。
pub async fn patch_app_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    patch: Value,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = app_config_path(&dir);

    // 拿当前缓存（可能是默认配置，若尚未加载则先加载）。
    let current = {
        let mut guard = app_store().cache.lock().await;
        if guard.is_none() {
            let data = super::read_to_string(&path).unwrap_or_default();
            let parsed = super::yaml_parse_or(&data, clone_default_config());
            *guard = Some(super::deep_merge_defaults(clone_default_config(), &parsed));
        }
        guard.clone().unwrap_or_else(clone_default_config)
    };

    let replace_nameserver_policy = patch.get("nameserverPolicy").is_some();
    let mut next = current;
    let patch_obj = patch.as_object().cloned().unwrap_or_default();
    merge::deep_merge(
        &mut next,
        &Value::Object(patch_obj.into_iter().collect()),
        false,
    );

    if replace_nameserver_policy {
        let np = patch
            .get("nameserverPolicy")
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default()));
        next["nameserverPolicy"] = np;
    }
    next["maxLogFileSize"] = normalize_max_log_file_size_mb(&next["maxLogFileSize"]);

    store_and_write(app_store(), &path, next.clone()).await?;
    // 侧效果：日志上限 / 内核日志开关立即生效（对照 app.ts）。
    if let Some(mb) = next["maxLogFileSize"].as_u64() {
        crate::core_log::set_global_max_log_file_size_mb(mb as f64);
    }
    crate::core_log::set_core_log_disabled(next["disableCoreLog"] == Value::Bool(true));
    // 流量统计开关（缺省开启，与 template.rs 一致）
    crate::traffic_stats::set_enabled(next["enableTrafficLogger"] != Value::Bool(false));
    emit_app_config_updated(app);
    Ok(())
}

/// `patchAppConfig` channel。
#[tauri::command]
pub async fn patch_app_config<R: Runtime>(app: AppHandle<R>, patch: Value) -> Result<(), String> {
    patch_app_config_impl(&app, patch).await
}

/// 把默认配置和已解析配置合并（TS 用 `deepMerge(cloneDefaultConfig(), parsedConfig)`）。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_max_log_file_size() {
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from(10)),
            Value::from(10)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from(0)),
            Value::from(1)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from(-5)),
            Value::from(1)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from(3.9)),
            Value::from(3)
        );
        // JS Number() 强制转换：null/空串/false → 0 → 下限 1；true → 1；数字字符串 → 对应值
        assert_eq!(normalize_max_log_file_size_mb(&Value::Null), Value::from(1));
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::String("".into())),
            Value::from(1)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::Bool(false)),
            Value::from(1)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::Bool(true)),
            Value::from(1)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::String("12".into())),
            Value::from(12)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::Array(vec![])),
            Value::from(1)
        );
        // 非数字字符串回退默认 10
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from("abc")),
            Value::from(10)
        );
    }

    #[test]
    fn merges_defaults() {
        let d = template::default_config();
        let parsed = serde_json::json!({"language": "en-US", "maxLogFileSize": 50});
        let merged = super::super::deep_merge_defaults(d, &parsed);
        assert_eq!(merged["language"], "en-US");
        assert_eq!(merged["maxLogFileSize"], 50);
        // 默认值仍保留
        assert_eq!(merged["core"], "mihomo");
    }
}

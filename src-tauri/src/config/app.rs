//! `config.yaml`：getAppConfig / patchAppConfig，语义对照 `src/main/config/app.ts`。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{app_store, emit_app_config_updated, load_cached, store_and_write};
use crate::paths::{app_config_path, data_dir};
use crate::{merge, template};

const DEFAULT_MIN_MAX_LOG_FILE_SIZE_MB: u64 = 1;
const DEFAULT_MAX_LOG_FILE_SIZE_MB: u64 = 10;

/// `logFile.ts` 的 `normalizeMaxLogFileSizeMB`。
pub fn normalize_max_log_file_size_mb(value: &Value) -> Value {
    let num = value.as_f64().or_else(|| value.as_u64().map(|v| v as f64));
    match num {
        Some(n) if n.is_finite() => {
            let floor = n.floor() as u64;
            let v = std::cmp::max(DEFAULT_MIN_MAX_LOG_FILE_SIZE_MB, floor);
            Value::from(v)
        }
        _ => Value::from(DEFAULT_MAX_LOG_FILE_SIZE_MB),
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
        // 非数字 / 字符串 / null 回退默认 10
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::from("abc")),
            Value::from(10)
        );
        assert_eq!(
            normalize_max_log_file_size_mb(&Value::Null),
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

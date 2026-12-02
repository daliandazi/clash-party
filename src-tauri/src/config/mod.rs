//! 配置层：config.yaml / mihomo.yaml / profile.yaml / override.yaml / plugin.yaml。
//!
//! Rust 持有内存缓存，每个文件一把 `tokio::sync::Mutex` 串行化读改写与缓存访问，
//! 写入用原子写（`fsutil::atomic_write`）。默认值照搬 `src/main/utils/template.ts`，
//! 补默认值与 `deepMerge` 的合并语义一致。事件用 `events::notify` 发出，与 Node 同名。

pub mod app;
pub mod mihomo;
pub mod overrides;
pub mod plugin;
pub mod profile;
pub mod remote;
pub mod smart_override;

use std::path::Path;

use crate::{events, fsutil, i18n};

/// 读数据目录内某文件为 UTF-8 字符串。
pub(crate) fn read_to_string(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// 原子写入字符串，必要时先创建父目录（目录不存在时 Node 的 atomicWriteFile 会失败；
/// 这里保守地只在父目录已存在时写入，与 Node 一致）。
pub(crate) fn atomic_write_string(path: &Path, content: &str) -> Result<(), String> {
    fsutil::atomic_write(path, content.as_bytes())
}

/// 内核平台字符串（darwin/win32/linux），与 node `process.platform` 一致。
pub(crate) fn platform() -> &'static str {
    crate::template::current_platform()
}

/// 语言取 `config.yaml` 的 `language`，默认 `zh-CN`，用于 i18n 文案。
pub(crate) fn language(config: &serde_json::Value) -> &str {
    config
        .get("language")
        .and_then(|v| v.as_str())
        .unwrap_or("zh-CN")
}

/// 每个文件一把锁，保证单写。
pub(crate) struct FileStore {
    cache: tokio::sync::Mutex<Option<serde_json::Value>>,
}

impl FileStore {
    pub(crate) fn new() -> Self {
        FileStore {
            cache: tokio::sync::Mutex::new(None),
        }
    }
}

// 进程级单例缓存，按文件区分。
static APP_STORE: std::sync::LazyLock<FileStore> = std::sync::LazyLock::new(FileStore::new);
static MIHOMO_STORE: std::sync::LazyLock<FileStore> = std::sync::LazyLock::new(FileStore::new);
static PROFILE_STORE: std::sync::LazyLock<FileStore> = std::sync::LazyLock::new(FileStore::new);
static OVERRIDE_STORE: std::sync::LazyLock<FileStore> = std::sync::LazyLock::new(FileStore::new);
static PLUGIN_STORE: std::sync::LazyLock<FileStore> = std::sync::LazyLock::new(FileStore::new);

pub(crate) fn app_store() -> &'static FileStore {
    &APP_STORE
}
pub(crate) fn mihomo_store() -> &'static FileStore {
    &MIHOMO_STORE
}
pub(crate) fn profile_store() -> &'static FileStore {
    &PROFILE_STORE
}
pub(crate) fn override_store() -> &'static FileStore {
    &OVERRIDE_STORE
}
pub(crate) fn plugin_store() -> &'static FileStore {
    &PLUGIN_STORE
}

/// 从进程级缓存读取；未缓存时读盘并缓存。`force` 为 true 强制重读。
pub(crate) async fn load_cached(
    store: &'static FileStore,
    path: &Path,
    default: serde_json::Value,
    force: bool,
) -> Result<serde_json::Value, String> {
    let mut guard = store.cache.lock().await;
    if force || guard.is_none() {
        let data = read_to_string(path)?;
        let parsed = yaml_parse_or(&data, default.clone());
        *guard = Some(parsed);
    }
    Ok(guard.clone().unwrap_or(default))
}

/// 写入并更新缓存（在持有锁的情况下调用）。
pub(crate) async fn store_and_write(
    store: &'static FileStore,
    path: &Path,
    value: serde_json::Value,
) -> Result<(), String> {
    let mut guard = store.cache.lock().await;
    atomic_write_string(path, &crate::yaml::stringify(&value))?;
    *guard = Some(value);
    Ok(())
}

/// 解析 YAML；失败或非 object 时返回默认值（与 `parse()` 返回 `{}` 一致）。
pub(crate) fn yaml_parse_or(content: &str, default: serde_json::Value) -> serde_json::Value {
    let v = crate::yaml::parse(content);
    if v.is_object() { v } else { default }
}

/// 默认值 `deepMerge` 解析值（TS `deepMerge(cloneDefaultConfig(), parsedConfig)`）。
pub(crate) fn deep_merge_defaults(
    default: serde_json::Value,
    parsed: &serde_json::Value,
) -> serde_json::Value {
    let mut d = default;
    crate::merge::deep_merge(&mut d, parsed, false);
    d
}

/// 发 `appConfigUpdated` 事件。
pub(crate) fn emit_app_config_updated<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    events::notify(app, "appConfigUpdated");
}

/// 发 `controledMihomoConfigUpdated` 事件。
pub(crate) fn emit_controled_mihomo_config_updated<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    events::notify(app, "controledMihomoConfigUpdated");
}

/// 发 `profileConfigUpdated` 事件。
pub(crate) fn emit_profile_config_updated<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    events::notify(app, "profileConfigUpdated");
}

/// 发 `pluginConfigUpdated` 事件。
pub(crate) fn emit_plugin_config_updated<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    events::notify(app, "pluginConfigUpdated");
}

/// node_client 调用（scheduleRuntimeConfigUpload、createOverride 下载等副作用仍走 Node）。
pub(crate) async fn node_invoke(
    channel: &str,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    crate::node_client::invoke(channel, args).await
}

pub(crate) fn i18n_t(lang: &str, key: &str) -> String {
    i18n::t(lang, key)
}

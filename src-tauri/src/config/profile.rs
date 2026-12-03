//! `profile.yaml`：profile item CRUD，语义对照 `src/main/config/profile.ts`。
//! 需要下载/内核重启（changeCurrentProfile、addProfileItem 的 generateProfile）直接调 Rust 实现。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{emit_profile_config_updated, i18n_t, load_cached, profile_store, store_and_write};
use crate::config::remote::FetchResult;
use crate::paths::{data_dir, data_dir_join};

fn clone_default_profile_config() -> Value {
    crate::template::default_profile_config()
}

fn profile_path(dir: &std::path::Path) -> std::path::PathBuf {
    data_dir_join(dir, "profile.yaml")
}

async fn load<R: Runtime>(app: &AppHandle<R>, force: bool) -> Result<Value, String> {
    let dir = data_dir(app)?;
    let path = profile_path(&dir);
    load_cached(
        profile_store(),
        &path,
        clone_default_profile_config(),
        force,
    )
    .await
}

/// 空 profile 项的默认展示（TS 用 i18next.t('profiles.emptyProfile')）。
fn empty_profile_name(lang: &str) -> Value {
    Value::String(i18n_t(lang, "profiles.emptyProfile"))
}

/// `id` 为空串或 `"default"` 时视为未选（对 TS 的 `!id || id === 'default'`）。
fn should_use_default_profile_id(id: &str) -> bool {
    id.is_empty() || id == "default"
}

/// `getProfileConfig` 核心逻辑（读时把非数组 `items` 归一为 `[]`，对照 TS 自愈）。
pub async fn get_profile_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    force: bool,
) -> Result<Value, String> {
    let config = load(app, force).await?;
    Ok(ensure_items(config))
}

/// `getProfileConfig` channel。
#[tauri::command]
pub async fn get_profile_config<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<Value, String> {
    get_profile_config_impl(&app, force.unwrap_or(false)).await
}

/// `setProfileConfig` 核心逻辑。
pub async fn set_profile_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    config: Value,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = profile_path(&dir);
    let next = ensure_items(config);
    store_and_write(profile_store(), &path, next).await
}

/// `setProfileConfig` channel。
#[tauri::command]
pub async fn set_profile_config<R: Runtime>(
    app: AppHandle<R>,
    config: Value,
) -> Result<(), String> {
    set_profile_config_impl(&app, config).await
}

fn ensure_items(config: Value) -> Value {
    let mut c = config;
    if !c.get("items").map(|v| v.is_array()).unwrap_or(false) {
        c["items"] = Value::Array(Vec::new());
    }
    c
}

/// `getProfileItem` 核心逻辑。`id` 缺失、空串或 `"default"` 均返回默认本地配置项（对 TS 的 `!id || id === 'default'`）。
pub async fn get_profile_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: Option<String>,
) -> Result<Value, String> {
    let Some(id) = id.filter(|i| !should_use_default_profile_id(i)) else {
        let lang = super::app::get_app_config_value(app, false)
            .await
            .map(|c| super::language(&c).to_string())
            .unwrap_or_else(|_| "zh-CN".to_string());
        return Ok(serde_json::json!({
            "id": "default",
            "type": "local",
            "name": empty_profile_name(&lang),
        }));
    };
    let config = load(app, false).await?;
    let found = config
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        })
        .cloned();
    Ok(found.unwrap_or(Value::Null))
}

/// `getProfileItem` channel。
#[tauri::command]
pub async fn get_profile_item<R: Runtime>(
    app: AppHandle<R>,
    id: Option<String>,
) -> Result<Value, String> {
    get_profile_item_impl(&app, id).await
}

/// `getCurrentProfileItem` 核心逻辑。
pub async fn get_current_profile_item_impl<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<Value, String> {
    let config = load(app, false).await?;
    let current = config
        .get("current")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    match current {
        Some(id) => {
            let found = config
                .get("items")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                })
                .cloned();
            if let Some(f) = found {
                Ok(f)
            } else {
                default_profile_item(app).await
            }
        }
        None => default_profile_item(app).await,
    }
}

/// `getCurrentProfileItem` channel。
#[tauri::command]
pub async fn get_current_profile_item<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    get_current_profile_item_impl(&app).await
}

async fn default_profile_item<R: Runtime>(app: &AppHandle<R>) -> Result<Value, String> {
    let lang = super::app::get_app_config_value(app, false)
        .await
        .map(|c| super::language(&c).to_string())
        .unwrap_or_else(|_| "zh-CN".to_string());
    Ok(serde_json::json!({
        "id": "default",
        "type": "local",
        "name": empty_profile_name(&lang),
    }))
}

/// `updateProfileItem` 核心逻辑。
pub async fn update_profile_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Profile id missing".to_string())?
        .to_string();
    let dir = data_dir(app)?;
    let path = profile_path(&dir);
    let mut config = load(app, true).await?;
    let items = config
        .get_mut("items")
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| "Profile config items invalid".to_string())?;
    let idx = items
        .iter()
        .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        .ok_or_else(|| "Profile not found".to_string())?;
    items[idx] = item;
    store_and_write(profile_store(), &path, config).await
}

/// `updateProfileItem` channel。
#[tauri::command]
pub async fn update_profile_item<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<(), String> {
    update_profile_item_impl(&app, item).await
}

/// `removeProfileItem` 核心逻辑。内核重启直接调 Rust core_manager。
pub async fn remove_profile_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = profile_path(&dir);

    // 先移除 Rust 侧 profile updater
    crate::profile_updater::remove_profile_updater(&id);

    let mut config = load(app, true).await?;
    let mut should_restart = false;
    let mut removed_item: Option<Value> = None;
    let current_was_removed = config.get("current").and_then(|v| v.as_str()) == Some(id.as_str());
    if let Some(items) = config.get_mut("items").and_then(|v| v.as_array_mut()) {
        let idx = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
        if let Some(idx) = idx {
            removed_item = Some(items.remove(idx));
        }
        if current_was_removed {
            should_restart = true;
            let next = items
                .first()
                .and_then(|i| i.get("id").and_then(|v| v.as_str()))
                .map(|s| Value::String(s.to_string()))
                .unwrap_or(Value::Null);
            if next.is_null() {
                if let Some(obj) = config.as_object_mut() {
                    obj.remove("current");
                }
            } else {
                config["current"] = next;
            }
        }
    }
    store_and_write(profile_store(), &path, config).await?;

    // 删除 profile 文件
    let profile_file = data_dir_join(&dir, &format!("profiles/{id}.yaml"));
    let _ = std::fs::remove_file(&profile_file);

    if should_restart && let Some(h) = crate::events::latest_app_handle() {
        let _ = crate::core_manager::restart_core(h, false).await;
    }
    // 删除 profile 工作目录（副作用，Node 端有 pkexec 处理；先尝试直接删）
    let work = data_dir_join(&dir, &format!("work/{id}"));
    let _ = std::fs::remove_dir_all(&work);
    emit_profile_config_updated(app);

    // 插件 profile 级联（对照 TS `removeProfileItem`）：revoke 设备 → 删 vault → 删插件记录。
    if let Some(removed) = &removed_item
        && removed.get("type").and_then(|v| v.as_str()) == Some("plugin")
        && let Some(plugin_id) = removed
            .get("pluginId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
    {
        // best-effort 通知服务端解绑设备（需 vault）；失败不阻塞本地删除。
        crate::plugin::index::revoke_plugin_device_impl(app, plugin_id).await;
        crate::config::plugin::remove_plugin_item_impl(app, plugin_id.to_string()).await?;
        crate::plugin::vault::remove_vault(&dir, plugin_id).await?;
    }
    Ok(())
}

/// `removeProfileItem` channel。
#[tauri::command]
pub async fn remove_profile_item<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    remove_profile_item_impl(&app, id).await
}

// ---------------------------------------------------------------------------
// L1 part D：远程订阅下载、changeCurrentProfile、convertMrsRuleset、插件 profile
// ---------------------------------------------------------------------------

/// 与 TS 一样：`new Date().getTime().toString(16)`。
pub(crate) fn timestamp_hex() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms:x}")
}

/// `getAppVersion`：与 Electron `app.getVersion()` 一致（包版本）。
pub(crate) fn app_version<R: Runtime>(app: &AppHandle<R>) -> String {
    app.package_info().version.to_string()
}

/// 读取 app config 字段（default 与 TS 一致）。
struct FetchConfig {
    user_agent: String,
    subscription_timeout_ms: u64,
    diff_work_dir: bool,
    core: String,
    use_hot_reload_profile: bool,
    hot_reload_profile_auto_close_connection: bool,
}

async fn read_fetch_config<R: Runtime>(app: &AppHandle<R>) -> FetchConfig {
    let cfg = super::app::get_app_config_value(app, false)
        .await
        .unwrap_or_else(|_| crate::template::default_config());
    let user_agent = cfg
        .get("userAgent")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let subscription_timeout_ms = cfg
        .get("subscriptionTimeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(30_000);
    let diff_work_dir = cfg
        .get("diffWorkDir")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let core = cfg
        .get("core")
        .and_then(|v| v.as_str())
        .unwrap_or("mihomo")
        .to_string();
    let use_hot_reload_profile = cfg
        .get("useHotReloadProfile")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let hot_reload_profile_auto_close_connection = cfg
        .get("hotReloadProfileAutoCloseConnection")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    FetchConfig {
        user_agent,
        subscription_timeout_ms,
        diff_work_dir,
        core,
        use_hot_reload_profile,
        hot_reload_profile_auto_close_connection,
    }
}

/// `mihomo.yaml` 的 mixed-port（默认 7890）。
async fn read_mixed_port<R: Runtime>(app: &AppHandle<R>) -> u16 {
    super::mihomo::get_controled_mihomo_config_impl(app, false)
        .await
        .ok()
        .and_then(|c| {
            c.get("mixed-port")
                .and_then(|v| v.as_u64())
                .map(|v| v.min(65535) as u16)
        })
        .unwrap_or(crate::template::MIHOMO_MIXED_PORT as u16)
}

/// 用户设置的 updateTimeout（秒）→ 毫秒，否则用 subscriptionTimeout。
fn user_item_timeout_ms(update_timeout: Option<f64>, subscription_timeout: u64) -> u64 {
    match update_timeout {
        Some(t) if t > 0.0 => (t * 1000.0) as u64,
        _ => subscription_timeout,
    }
}

/// `createProfile` 里单个 profile item 的默认值构造（id 由调用方决定）。
pub(crate) fn build_profile_item(id: &str, item: &Value) -> Value {
    let item_type = item
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("local")
        .to_string();
    let default_name = if item_type == "remote" {
        "Remote File"
    } else {
        "Local File"
    };
    let mut new_item = serde_json::Map::new();
    new_item.insert("id".to_string(), Value::String(id.to_string()));
    new_item.insert(
        "name".to_string(),
        item.get("name")
            .cloned()
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| Value::String(default_name.to_string())),
    );
    new_item.insert("type".to_string(), Value::String(item_type));
    if let Some(url) = item.get("url").filter(|v| !v.is_null()) {
        new_item.insert("url".to_string(), url.clone());
    }
    new_item.insert(
        "interval".to_string(),
        item.get("interval").cloned().unwrap_or(Value::from(0)),
    );
    new_item.insert(
        "override".to_string(),
        item.get("override")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    new_item.insert(
        "useProxy".to_string(),
        item.get("useProxy").cloned().unwrap_or(Value::Bool(false)),
    );
    new_item.insert(
        "allowFixedInterval".to_string(),
        item.get("allowFixedInterval")
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    // autoUpdate 用 `??`（undefined/null 回退 false）
    new_item.insert(
        "autoUpdate".to_string(),
        item.get("autoUpdate")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    for key in [
        "authToken",
        "userAgent",
        "ageSecretKey",
        "updateTimeout",
        "pluginId",
    ] {
        if let Some(v) = item.get(key).filter(|v| !v.is_null()) {
            new_item.insert(key.to_string(), v.clone());
        }
    }
    new_item.insert(
        "updated".to_string(),
        Value::from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        ),
    );
    Value::Object(new_item)
}

/// 并发去重：key 为 `id::url`，共享下载结果（对照 TS 的 inflightRemoteFetches）。
type InflightCell = std::sync::Arc<tokio::sync::OnceCell<Result<Value, String>>>;
static INFLIGHT: std::sync::LazyLock<
    tokio::sync::Mutex<std::collections::HashMap<String, InflightCell>>,
> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(std::collections::HashMap::new()));

/// 校验候选 profile（generateProfile 到临时目录 + mihomo -t），对照 `validateRemoteProfileCandidate`。
async fn validate_remote_profile_candidate<R: Runtime>(
    app: &AppHandle<R>,
    item: &Value,
    content: &str,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("default")
        .to_string();
    let age_secret_key = item
        .get("ageSecretKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let candidate_dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let candidate_path = candidate_dir.path().join("config.yaml");

    let result = async {
        let fetch_cfg = read_fetch_config(app).await;
        let base_profile = crate::factory::parse_profile_content(content, &age_secret_key, &id)?;
        let override_ids = item
            .get("override")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let opts = crate::factory::GenerateProfileOptions {
            profile_id: Some(id.clone()),
            base_profile: Some(base_profile),
            age_secret_key: Some(age_secret_key.clone()),
            profile_override_ids: Some(override_ids),
            output_path: Some(candidate_path.to_string_lossy().to_string()),
            update_runtime_config: Some(false),
        };
        crate::factory::generate_profile_impl(app, None, opts).await?;
        let lang = super::app::get_app_config_value(app, false)
            .await
            .map(|c| super::language(&c).to_string())
            .unwrap_or_else(|_| "zh-CN".to_string());
        check_profile_config(
            &dir,
            &candidate_path,
            &fetch_cfg.core,
            &age_secret_key,
            &lang,
        )
        .await?;
        Ok::<(), String>(())
    }
    .await;

    let _ = std::fs::remove_dir_all(candidate_dir.path());
    result
}

/// `checkProfileConfig`：`mihomo -t -f configPath -d testDir`，错误文案用 i18n。
async fn check_profile_config(
    data_dir: &std::path::Path,
    config_path: &std::path::Path,
    core: &str,
    age_secret_key: &str,
    lang: &str,
) -> Result<(), String> {
    let core_path = crate::paths::core_path(core);
    let test_dir = crate::paths::test_dir(data_dir);
    // 环境变量：CLASH_AGE_SECRET_KEY = parseAgeSecretKeys(ageSecretKey).join('\n')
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

    let label = crate::i18n::t(lang, "mihomo.error.profileCheckFailed");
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

/// `createProfile` 核心实现。
pub async fn create_profile_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<Value, String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(timestamp_hex);
    let new_item = build_profile_item(&id, &item);
    let item_type = new_item
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("local");

    if item_type == "local" {
        let file = item.get("file").and_then(|v| v.as_str()).unwrap_or("");
        set_profile_str_impl(app, id.clone(), file.to_string()).await?;
        return Ok(new_item);
    }

    // remote
    let url = item
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Empty URL".to_string())?
        .to_string();

    let dedup_key = format!("{id}::{url}");
    let cell = {
        let mut guard = INFLIGHT.lock().await;
        guard
            .entry(dedup_key.clone())
            .or_insert_with(|| std::sync::Arc::new(tokio::sync::OnceCell::new()))
            .clone()
    };

    let result = {
        let app = app.clone();
        let new_item = new_item.clone();
        let url = url.clone();
        let item = item.clone();
        let id = id.clone();
        cell.get_or_init(move || fetch_and_save_profile(app, id, url, item, new_item))
            .await
            .clone()
    };

    // 完成后移除，失败的调用下次会重试（对照 TS 的 finally delete）。
    {
        let mut guard = INFLIGHT.lock().await;
        guard.remove(&dedup_key);
    }

    result
}

/// 执行远程下载 + 落盘（OnceCell 闭包体）。
async fn fetch_and_save_profile<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    url: String,
    item: Value,
    mut new_item: Value,
) -> Result<Value, String> {
    let fetch_cfg = read_fetch_config(&app).await;
    let mixed_port = read_mixed_port(&app).await;

    let update_timeout = item.get("updateTimeout").and_then(|v| v.as_f64());
    let timeout_ms = user_item_timeout_ms(update_timeout, fetch_cfg.subscription_timeout_ms);

    let item_user_agent = item.get("userAgent").and_then(|v| v.as_str());
    let default_ua = format!("mihomo.party/v{} (clash.meta)", app_version(&app));
    let user_agent = item_user_agent
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| {
            if fetch_cfg.user_agent.is_empty() {
                Some(default_ua.clone())
            } else {
                Some(fetch_cfg.user_agent.clone())
            }
        })
        .unwrap_or(default_ua);

    let age_secret_key = new_item
        .get("ageSecretKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let auth_token = item
        .get("authToken")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let base = crate::config::remote::FetchOptions {
        url: url.clone(),
        use_proxy: false,
        mixed_port,
        user_agent: user_agent.clone(),
        age_secret_key: age_secret_key.clone(),
        auth_token: auth_token.clone(),
        timeout: std::time::Duration::from_millis(timeout_ms),
    };

    let use_proxy = new_item
        .get("useProxy")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let result = if use_proxy {
        let opts = crate::config::remote::FetchOptions {
            use_proxy: true,
            ..base
        };
        crate::config::remote::fetch_subscription(&opts).await
    } else {
        match crate::config::remote::fetch_subscription(&base).await {
            Ok(r) => Ok(r),
            Err(direct_error) => {
                log::warn!(
                    "Direct remote profile fetch failed id={id} url={}; trying proxy fallback",
                    crate::config::remote::redact_subscription_url(&url)
                );
                let opts = crate::config::remote::FetchOptions {
                    use_proxy: true,
                    timeout: std::time::Duration::from_millis(fetch_cfg.subscription_timeout_ms),
                    ..base
                };
                match crate::config::remote::fetch_subscription(&opts).await {
                    Ok(r) => Ok(r),
                    Err(_) => Err(direct_error),
                }
            }
        }
    }?;

    let FetchResult { data, headers } = result;

    // content-disposition → name（仅默认名）
    if let Some(cd) = headers.get("content-disposition").and_then(|v| v.as_str())
        && new_item.get("name").and_then(|v| v.as_str()) == Some("Remote File")
    {
        let name = crate::config::remote::parse_filename(cd);
        new_item["name"] = Value::String(name);
    }
    if let Some(home) = headers.get("profile-web-page-url").and_then(|v| v.as_str()) {
        new_item["home"] = Value::String(home.to_string());
    }
    let allow_fixed_interval = item
        .get("allowFixedInterval")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if let Some(interval) = headers
        .get("profile-update-interval")
        .and_then(|v| v.as_str())
        && !allow_fixed_interval
    {
        let hours = interval.parse::<f64>().unwrap_or(f64::NAN);
        if let Some(mins) = crate::config::remote::profile_update_interval_minutes(hours) {
            new_item["interval"] = Value::from(mins);
        }
    }
    if let Some(si) = headers
        .get("subscription-userinfo")
        .and_then(|v| v.as_str())
    {
        new_item["extra"] = crate::config::remote::parse_subinfo(si);
    }

    validate_remote_profile_candidate(&app, &new_item, &data).await?;
    write_profile_file(&app, &id, &data).await?;
    log::info!(
        "Remote profile saved id={id} name={} bytes={}",
        new_item.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        data.len()
    );
    Ok(new_item)
}

/// 写 `profiles/{id}.yaml`（不触发 reload；reload 由 setProfileStr 统一处理）。
async fn write_profile_file<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    content: &str,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = crate::paths::profile_path(&dir, id)?;
    crate::fsutil::atomic_write_async(path, content.as_bytes().to_vec()).await
}

/// `setProfileStr` 核心实现。
pub async fn set_profile_str_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
    content: String,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = crate::paths::profile_path(&dir, &id)?;

    // 读取最新配置（force）判断是否是当前 profile
    let current = load(app, true)
        .await?
        .get("current")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    crate::fsutil::atomic_write_async(path, content.into_bytes()).await?;

    if current.as_deref() == Some(id.as_str()) {
        match crate::mihomo_api::mihomo_hot_reload_config(app).await {
            Ok(()) => log::info!("Config reloaded successfully"),
            Err(e) => {
                log::error!("Failed to reload config: {e}");
                log::info!("Falling back to restart core");
                let app_handle = crate::events::latest_app_handle()
                    .ok_or_else(|| "No app handle available".to_string())?;
                crate::core_manager::restart_core(app_handle, false)
                    .await
                    .map_err(|restart_err| {
                        log::error!("Failed to restart core: {restart_err}");
                        restart_err
                    })?;
            }
        }
    }
    Ok(())
}

/// `setProfileStr` channel（已迁到 Rust，见 rust-routes）。
#[tauri::command]
pub async fn set_profile_str<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    content: String,
) -> Result<(), String> {
    set_profile_str_impl(&app, id, content).await
}

/// `changeCurrentProfile` 核心实现。
static CHANGE_PROFILE_QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn change_current_profile_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<(), String> {
    // 串行化 profile 切换（对照 TS 的 changeProfileQueue），避免并发切换竞态。
    let _guard = CHANGE_PROFILE_QUEUE.lock().await;
    let dir = data_dir(app)?;
    let path = profile_path(&dir);

    let current = load(app, false)
        .await?
        .get("current")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if current.as_deref() == Some(id.as_str()) {
        return Ok(());
    }

    // 更新 current，失败时回滚
    let mut config = load(app, true).await?;
    config["current"] = Value::String(id.clone());
    store_and_write(profile_store(), &path, config).await?;

    let result = async {
        let cfg = read_fetch_config(app).await;
        if cfg.use_hot_reload_profile {
            crate::mihomo_api::mihomo_hot_reload_config(app).await?;
            if cfg.hot_reload_profile_auto_close_connection {
                let _ = crate::mihomo_api::mihomo_close_all_connections().await;
            }
        } else {
            let app_handle = crate::events::latest_app_handle()
                .ok_or_else(|| "No app handle available".to_string())?;
            crate::core_manager::restart_core(app_handle, false).await?;
        }
        Ok::<(), String>(())
    }
    .await;

    if let Err(e) = result {
        // 回滚
        let mut rollback = load(app, true).await?;
        match current {
            Some(c) => rollback["current"] = Value::String(c),
            None => {
                if let Some(o) = rollback.as_object_mut() {
                    o.remove("current");
                }
            }
        }
        store_and_write(profile_store(), &path, rollback).await?;
        return Err(e);
    }
    Ok(())
}

/// `changeCurrentProfile` channel。
#[tauri::command]
pub async fn change_current_profile<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> Result<(), String> {
    change_current_profile_impl(&app, id).await
}

/// `addProfileItem` 核心实现。
pub async fn add_profile_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    let new_item = create_profile_impl(app, item.clone()).await?;
    let new_id = new_item
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut should_change_current = false;
    let mut new_profile_is_current_after_update = false;

    let dir = data_dir(app)?;
    let path = profile_path(&dir);
    let mut config = load(app, true).await?;
    {
        let items = config
            .get_mut("items")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Profile config items invalid".to_string())?;
        if let Some(idx) = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(new_id.as_str()))
        {
            items[idx] = new_item.clone();
        } else {
            items.push(new_item.clone());
        }
        // 没有 current 时，新 profile 成为 current
        if config.get("current").and_then(|v| v.as_str()).is_none() {
            should_change_current = true;
            new_profile_is_current_after_update = true;
        }
    }
    store_and_write(profile_store(), &path, config).await?;

    if new_profile_is_current_after_update {
        let cfg = read_fetch_config(app).await;
        if cfg.diff_work_dir
            && let Err(e) =
                crate::factory::generate_profile_impl(app, None, Default::default()).await
        {
            log::warn!("Failed to generate profile for new subscription: {e}");
        }
    }

    if should_change_current {
        change_current_profile_impl(app, new_id.clone()).await?;
    }

    // 更新器已迁到 Rust
    crate::profile_updater::add_profile_updater(new_item.clone());
    Ok(())
}

/// `addProfileItem` channel。
#[tauri::command]
pub async fn add_profile_item<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<(), String> {
    add_profile_item_impl(&app, item).await
}

/// `createProfile` channel。
#[tauri::command]
pub async fn create_profile<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<Value, String> {
    create_profile_impl(&app, item).await
}

/// `convertMrsRuleset` 核心实现。
pub async fn convert_mrs_ruleset_impl<R: Runtime>(
    app: &AppHandle<R>,
    file_path: String,
    behavior: String,
) -> Result<String, String> {
    const MRS_RULESET_BEHAVIORS: [&str; 3] = ["domain", "ipcidr", "classical"];
    if !MRS_RULESET_BEHAVIORS.contains(&behavior.as_str()) {
        return Err(format!("Unsupported ruleset behavior: {behavior}"));
    }

    let cfg = read_fetch_config(app).await;
    let core_path = crate::paths::core_path(&cfg.core);

    let full_path = if is_absolute_path(&file_path) {
        std::path::PathBuf::from(&file_path)
    } else {
        crate::paths::work_dir(
            &data_dir(app)?,
            cfg.diff_work_dir,
            load(app, false)
                .await?
                .get("current")
                .and_then(|v| v.as_str()),
        )
        .join(&file_path)
    };

    let temp_dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let temp_path = temp_dir.path().join("convert.txt");

    let output = tokio::process::Command::new(&core_path)
        .arg("convert-ruleset")
        .arg(&behavior)
        .arg("mrs")
        .arg(&full_path)
        .arg(&temp_path)
        .output()
        .await
        .map_err(|e| format!("Failed to run convert-ruleset: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(format!("convert-ruleset failed: {}", stderr.trim()));
    }

    let content = tokio::fs::read_to_string(&temp_path)
        .await
        .map_err(|e| format!("{}: {e}", temp_path.display()))?;
    let _ = std::fs::remove_file(&temp_path);
    Ok(content)
}

/// `convertMrsRuleset` channel。
#[tauri::command]
pub async fn convert_mrs_ruleset<R: Runtime>(
    app: AppHandle<R>,
    file_path: String,
    behavior: String,
) -> Result<String, String> {
    convert_mrs_ruleset_impl(&app, file_path, behavior).await
}

/// 与 `config/profile.ts` 的 `isAbsolutePath` 一致。
fn is_absolute_path(path: &str) -> bool {
    path.starts_with('/') || {
        let bytes = path.as_bytes();
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
    }
}

/// `upsertPluginProfile` 核心实现（写入 profile 文件 + 维护 item）。
pub async fn upsert_plugin_profile_impl<R: Runtime>(
    app: &AppHandle<R>,
    meta: Value,
    content: String,
) -> Result<(), String> {
    let profile_id = meta
        .get("profileId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "plugin profile id missing".to_string())?
        .to_string();
    set_profile_str_impl(app, profile_id.clone(), content).await?;

    let dir = data_dir(app)?;
    let path = profile_path(&dir);
    let mut is_new = false;
    let mut config = load(app, true).await?;
    {
        let items = config
            .get_mut("items")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Profile config items invalid".to_string())?;
        let plugin_id = meta
            .get("pluginId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let name = meta
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let interval = meta.get("interval").cloned().unwrap_or(Value::from(0));
        let auto_update = meta
            .get("autoUpdate")
            .cloned()
            .unwrap_or(Value::Bool(false));
        let mut item = serde_json::Map::new();
        item.insert("id".to_string(), Value::String(profile_id.clone()));
        item.insert("type".to_string(), Value::String("plugin".to_string()));
        item.insert("name".to_string(), Value::String(name));
        item.insert("pluginId".to_string(), Value::String(plugin_id));
        item.insert("interval".to_string(), interval);
        item.insert("autoUpdate".to_string(), auto_update);
        item.insert(
            "updated".to_string(),
            Value::from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            ),
        );
        let item = Value::Object(item);
        if let Some(idx) = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(profile_id.as_str()))
        {
            // 合并：保留原字段，覆盖新字段（对照 `{ ...config.items[idx], ...item }`）
            let mut merged = items[idx].clone();
            if let Some(o) = item.as_object() {
                for (k, v) in o {
                    merged[k] = v.clone();
                }
            }
            items[idx] = merged;
        } else {
            is_new = true;
            items.push(item);
        }
        if config.get("current").and_then(|v| v.as_str()).is_none() {
            config["current"] = Value::String(profile_id.clone());
        }
    }
    store_and_write(profile_store(), &path, config).await?;

    if is_new {
        let created = get_profile_item_impl(app, Some(profile_id)).await?;
        if !created.is_null() {
            crate::profile_updater::add_profile_updater(created);
        }
    }
    Ok(())
}

/// `upsertPluginProfile` channel。
#[tauri::command]
pub async fn upsert_plugin_profile<R: Runtime>(
    app: AppHandle<R>,
    meta: Value,
    content: String,
) -> Result<(), String> {
    upsert_plugin_profile_impl(&app, meta, content).await
}

/// `removePluginProfileContent` 核心实现。
pub async fn remove_plugin_profile_content_impl<R: Runtime>(
    app: &AppHandle<R>,
    profile_id: String,
) -> Result<(), String> {
    remove_profile_item_impl(app, profile_id).await
}

/// `removePluginProfileContent` channel。
#[tauri::command]
pub async fn remove_plugin_profile_content<R: Runtime>(
    app: AppHandle<R>,
    profile_id: String,
) -> Result<(), String> {
    remove_plugin_profile_content_impl(&app, profile_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_items_adds_missing_items() {
        let c = ensure_items(serde_json::json!({"current": "a"}));
        assert_eq!(c["items"], serde_json::json!([]));
        let c2 = ensure_items(serde_json::json!({"items": [{"id": "x"}]}));
        assert_eq!(c2["items"], serde_json::json!([{"id": "x"}]));
    }

    #[test]
    fn timestamp_hex_is_nonempty_hex() {
        let t = timestamp_hex();
        assert!(!t.is_empty());
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn build_profile_item_applies_defaults_like_ts() {
        // remote 默认名 Remote File
        let item = build_profile_item("abc", &serde_json::json!({"type": "remote"}));
        assert_eq!(item["id"], "abc");
        assert_eq!(item["name"], "Remote File");
        assert_eq!(item["type"], "remote");
        assert_eq!(item["interval"], 0);
        assert_eq!(item["useProxy"], false);
        assert_eq!(item["autoUpdate"], false);
        assert_eq!(item["override"], serde_json::json!([]));
        assert_eq!(item["allowFixedInterval"], false);

        // local 默认名 Local File
        let item = build_profile_item("def", &serde_json::json!({"type": "local"}));
        assert_eq!(item["name"], "Local File");

        // 保留传入字段
        let item = build_profile_item(
            "x",
            &serde_json::json!({"type": "remote", "name": "My", "url": "http://u", "interval": 30, "autoUpdate": true, "ageSecretKey": "k"}),
        );
        assert_eq!(item["name"], "My");
        assert_eq!(item["url"], "http://u");
        assert_eq!(item["interval"], 30);
        assert_eq!(item["autoUpdate"], true);
        assert_eq!(item["ageSecretKey"], "k");
    }

    #[test]
    fn user_item_timeout_uses_update_timeout_or_default() {
        assert_eq!(user_item_timeout_ms(Some(30.0), 10000), 30000);
        assert_eq!(user_item_timeout_ms(Some(0.0), 10000), 10000);
        assert_eq!(user_item_timeout_ms(None, 10000), 10000);
    }

    #[test]
    fn detects_absolute_paths_like_node() {
        assert!(is_absolute_path("/a/b"));
        assert!(is_absolute_path("C:\\a\\b"));
        assert!(!is_absolute_path("a/b"));
        assert!(!is_absolute_path("C:/a"));
    }

    #[test]
    fn empty_or_default_id_maps_to_default_profile() {
        assert!(should_use_default_profile_id(""));
        assert!(should_use_default_profile_id("default"));
        assert!(!should_use_default_profile_id("abc"));
    }
}

//! `override.yaml`：override item CRUD，语义对照 `src/main/config/override.ts`。
//! 需要下载 remote override 时直接调 Rust 的 `createOverride` 等。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{load_cached, override_store, store_and_write};
use crate::paths::{data_dir, data_dir_join};

fn clone_default_override_config() -> Value {
    crate::template::default_override_config()
}

fn override_path(dir: &std::path::Path) -> std::path::PathBuf {
    data_dir_join(dir, "override.yaml")
}

async fn load<R: Runtime>(app: &AppHandle<R>, force: bool) -> Result<Value, String> {
    let dir = data_dir(app)?;
    let path = override_path(&dir);
    load_cached(
        override_store(),
        &path,
        clone_default_override_config(),
        force,
    )
    .await
}

/// `getOverrideConfig` 核心逻辑（读时把非数组 `items` 归一为 `[]`，对照 TS 自愈）。
pub async fn get_override_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    force: bool,
) -> Result<Value, String> {
    let config = load(app, force).await?;
    Ok(ensure_items(config))
}

/// 非数组 `items` 归一为 `[]`（对照 TS `if (!Array.isArray(cfg.items)) cfg.items = []`）。
fn ensure_items(mut config: Value) -> Value {
    if !config.get("items").map(|v| v.is_array()).unwrap_or(false) {
        config["items"] = Value::Array(Vec::new());
    }
    config
}

/// `getOverrideConfig` channel。
#[tauri::command]
pub async fn get_override_config<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<Value, String> {
    get_override_config_impl(&app, force.unwrap_or(false)).await
}

/// `setOverrideConfig` 核心逻辑。
pub async fn set_override_config_impl<R: Runtime>(
    app: &AppHandle<R>,
    config: Value,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = override_path(&dir);
    store_and_write(override_store(), &path, config).await
}

/// `setOverrideConfig` channel。
#[tauri::command]
pub async fn set_override_config<R: Runtime>(
    app: AppHandle<R>,
    config: Value,
) -> Result<(), String> {
    set_override_config_impl(&app, config).await
}

/// `getOverrideItem` 核心逻辑。
pub async fn get_override_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<Option<Value>, String> {
    let config = load(app, false).await?;
    let items = config.get("items").and_then(|v| v.as_array());
    Ok(items
        .and_then(|arr| {
            arr.iter()
                .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        })
        .cloned())
}

/// `getOverrideItem` channel。
#[tauri::command]
pub async fn get_override_item<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> Result<Option<Value>, String> {
    get_override_item_impl(&app, id).await
}

/// `getSmartOverrideContent`：读 smart-core-override 的 `file` 字段（TS 恒为 null，因 file 不落盘）。
#[tauri::command]
pub async fn get_smart_override_content<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Option<String>, String> {
    let item = get_override_item_impl(&app, "smart-core-override".to_string()).await?;
    Ok(item.and_then(|i| {
        i.get("file")
            .and_then(|f| f.as_str())
            .map(|s| s.to_string())
    }))
}

/// `updateOverrideItem` 核心逻辑（找不到抛错）。
pub async fn update_override_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Override id missing".to_string())?
        .to_string();
    let dir = data_dir(app)?;
    let path = override_path(&dir);
    let mut config = load(app, true).await?;
    let items = config
        .get_mut("items")
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| "Override config items invalid".to_string())?;
    let idx = items
        .iter()
        .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        .ok_or_else(|| "Override not found".to_string())?;
    items[idx] = item;
    store_and_write(override_store(), &path, config).await
}

/// `updateOverrideItem` channel。
#[tauri::command]
pub async fn update_override_item<R: Runtime>(
    app: AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    update_override_item_impl(&app, item).await
}

/// `addOverrideItem` 核心逻辑（remote 下载现由 Rust 完成）。
pub async fn add_override_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    // 先完成下载/落盘（可能耗时），再读改写
    let new_item = create_override_impl(app, item.clone()).await?;
    let dir = data_dir(app)?;
    let path = override_path(&dir);
    let mut config = load(app, true).await?;
    let items = config
        .get_mut("items")
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| "Override config items invalid".to_string())?;
    let new_id = new_item
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "createOverride returned no id".to_string())?
        .to_string();
    if let Some(idx) = items
        .iter()
        .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(new_id.as_str()))
    {
        items[idx] = new_item;
    } else {
        items.push(new_item);
    }
    store_and_write(override_store(), &path, config).await
}

/// `createOverride` 核心实现（remote 用 reqwest 下载，local 写空内容）。
pub async fn create_override_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<Value, String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(crate::config::profile::timestamp_hex);
    let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let default_name = if item_type == "remote" {
        "Remote File"
    } else {
        "Local File"
    };
    let ext = item
        .get("ext")
        .and_then(|v| v.as_str())
        .unwrap_or("js")
        .to_string();
    let mut new_item = serde_json::Map::new();
    new_item.insert("id".to_string(), Value::String(id.clone()));
    new_item.insert(
        "name".to_string(),
        item.get("name")
            .cloned()
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| Value::String(default_name.to_string())),
    );
    new_item.insert("type".to_string(), Value::String(item_type.to_string()));
    new_item.insert("ext".to_string(), Value::String(ext.clone()));
    if let Some(url) = item.get("url").filter(|v| !v.is_null()) {
        new_item.insert("url".to_string(), url.clone());
    }
    new_item.insert(
        "global".to_string(),
        item.get("global").cloned().unwrap_or(Value::Bool(false)),
    );
    new_item.insert(
        "updated".to_string(),
        Value::from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        ),
    );
    let new_item = Value::Object(new_item);

    match item_type {
        "remote" => {
            let mixed_port = crate::config::mihomo::get_controled_mihomo_config_impl(app, false)
                .await
                .ok()
                .and_then(|c| {
                    c.get("mixed-port")
                        .and_then(|v| v.as_u64())
                        .map(|v| v.min(65535) as u16)
                })
                .unwrap_or(crate::template::MIHOMO_MIXED_PORT as u16);
            let url = item
                .get("url")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Empty URL".to_string())?
                .to_string();
            let data = crate::config::remote::fetch_override(&url, mixed_port).await?;
            write_override_file(app, &id, &ext, &data).await?;
        }
        "local" => {
            let data = item.get("file").and_then(|v| v.as_str()).unwrap_or("");
            write_override_file(app, &id, &ext, data).await?;
        }
        _ => {} // 与 TS 一致：type 非 remote/local 时不写文件
    }

    Ok(new_item)
}

/// 写 `override/{id}.{ext}`。
async fn write_override_file<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    ext: &str,
    content: &str,
) -> Result<(), String> {
    if !matches!(ext, "js" | "yaml") {
        return Err(format!("only js/yaml can be written, got: {ext:?}"));
    }
    let dir = data_dir(app)?;
    let path = crate::paths::override_path(&dir, id, ext)?;
    crate::fsutil::atomic_write_async(path, content.as_bytes().to_vec()).await
}

/// `addOverrideItem` channel。
#[tauri::command]
pub async fn add_override_item<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<(), String> {
    add_override_item_impl(&app, item).await
}

/// `createOverride` channel。
#[tauri::command]
pub async fn create_override<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<Value, String> {
    create_override_impl(&app, item).await
}

/// `removeOverrideItem` 核心逻辑。
pub async fn remove_override_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = override_path(&dir);
    let mut config = load(app, true).await?;
    let mut removed_ext: Option<String> = None;
    if let Some(items) = config.get_mut("items").and_then(|v| v.as_array_mut()) {
        let idx = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()));
        if let Some(idx) = idx {
            removed_ext = items[idx]
                .get("ext")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            items.remove(idx);
        }
    }
    let Some(ext) = removed_ext else {
        return Ok(());
    };
    store_and_write(override_store(), &path, config).await?;
    // 删除 override 文件（rm，忽略不存在）
    let file = data_dir_join(&dir, &format!("override/{id}.{ext}"));
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// `removeOverrideItem` channel。
#[tauri::command]
pub async fn remove_override_item<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    remove_override_item_impl(&app, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_override_config_is_empty_items() {
        let c = clone_default_override_config();
        assert_eq!(c["items"], serde_json::json!([]));
    }

    #[test]
    fn ensure_items_normalizes_non_array() {
        assert_eq!(ensure_items(json!({})), json!({ "items": [] }));
        assert_eq!(
            ensure_items(json!({ "items": null })),
            json!({ "items": [] })
        );
        assert_eq!(
            ensure_items(json!({ "items": "x" })),
            json!({ "items": [] })
        );
        assert_eq!(
            ensure_items(json!({ "items": ["a"] })),
            json!({ "items": ["a"] })
        );
    }
}

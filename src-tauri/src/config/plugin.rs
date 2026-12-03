//! `plugin.yaml`：plugin item CRUD，语义对照 `src/main/config/plugin.ts`。

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use super::{emit_plugin_config_updated, load_cached, plugin_store, store_and_write};
use crate::paths::{data_dir, data_dir_join};

fn clone_default_plugin_config() -> Value {
    serde_json::json!({ "items": [] })
}

fn plugin_path(dir: &std::path::Path) -> std::path::PathBuf {
    data_dir_join(dir, "plugin.yaml")
}

async fn load<R: Runtime>(app: &AppHandle<R>, force: bool) -> Result<Value, String> {
    let dir = data_dir(app)?;
    let path = plugin_path(&dir);
    load_cached(plugin_store(), &path, clone_default_plugin_config(), force).await
}

/// 读改写并落盘的统一入口。
async fn update<R: Runtime>(
    app: &AppHandle<R>,
    f: impl FnOnce(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    let dir = data_dir(app)?;
    let path = plugin_path(&dir);
    let mut config = load(app, true).await?;
    f(&mut config)?;
    store_and_write(plugin_store(), &path, config).await?;
    emit_plugin_config_updated(app);
    Ok(())
}

/// `getPluginConfig` 核心逻辑（读时把非数组 `items` 归一为 `[]`，对照 TS 自愈）。
pub async fn get_plugin_config_impl<R: Runtime>(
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

/// `getPluginConfig` channel。
#[tauri::command]
pub async fn get_plugin_config<R: Runtime>(
    app: AppHandle<R>,
    force: Option<bool>,
) -> Result<Value, String> {
    get_plugin_config_impl(&app, force.unwrap_or(false)).await
}

/// `getPluginItem` 核心逻辑。
pub async fn get_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<Option<Value>, String> {
    let config = load(app, false).await?;
    Ok(config
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        })
        .cloned())
}

/// `getPluginItem` channel。
#[tauri::command]
pub async fn get_plugin_item<R: Runtime>(
    app: AppHandle<R>,
    id: String,
) -> Result<Option<Value>, String> {
    get_plugin_item_impl(&app, id).await
}

/// `addPluginItem` 核心逻辑（按 id upsert）。
pub async fn add_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Plugin id missing".to_string())?
        .to_string();
    update(app, move |c| {
        let items = c
            .get_mut("items")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Plugin config items invalid".to_string())?;
        let item = item.clone();
        if let Some(idx) = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
        {
            items[idx] = item;
        } else {
            items.push(item);
        }
        Ok(())
    })
    .await
}

/// `addPluginItem` channel。
#[tauri::command]
pub async fn add_plugin_item<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<(), String> {
    add_plugin_item_impl(&app, item).await
}

/// `updatePluginItem` 核心逻辑（找不到抛错）。
pub async fn update_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    item: Value,
) -> Result<(), String> {
    let id = item
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Plugin id missing".to_string())?
        .to_string();
    update(app, move |c| {
        let items = c
            .get_mut("items")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Plugin config items invalid".to_string())?;
        let idx = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            .ok_or_else(|| "Plugin not found".to_string())?;
        items[idx] = item.clone();
        Ok(())
    })
    .await
}

/// `updatePluginItem` channel。
#[tauri::command]
pub async fn update_plugin_item<R: Runtime>(app: AppHandle<R>, item: Value) -> Result<(), String> {
    update_plugin_item_impl(&app, item).await
}

/// `patchPluginItem` 核心逻辑。
pub async fn patch_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
    patch: Value,
) -> Result<(), String> {
    update(app, move |c| {
        let items = c
            .get_mut("items")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| "Plugin config items invalid".to_string())?;
        let idx = items
            .iter()
            .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            .ok_or_else(|| "Plugin not found".to_string())?;
        let mut merged = items[idx].clone();
        crate::merge::deep_merge(&mut merged, &patch, false);
        items[idx] = merged;
        Ok(())
    })
    .await
}

/// `patchPluginItem` channel。
#[tauri::command]
pub async fn patch_plugin_item<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    patch: Value,
) -> Result<(), String> {
    patch_plugin_item_impl(&app, id, patch).await
}

/// `removePluginItem` 核心逻辑。
pub async fn remove_plugin_item_impl<R: Runtime>(
    app: &AppHandle<R>,
    id: String,
) -> Result<(), String> {
    update(app, move |c| {
        if let Some(items) = c.get_mut("items").and_then(|v| v.as_array_mut()) {
            items.retain(|i| i.get("id").and_then(|v| v.as_str()) != Some(id.as_str()));
        }
        Ok(())
    })
    .await
}

/// `removePluginItem` channel。
#[tauri::command]
pub async fn remove_plugin_item<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    remove_plugin_item_impl(&app, id).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_plugin_config_is_empty_items() {
        assert_eq!(
            super::clone_default_plugin_config(),
            serde_json::json!({ "items": [] })
        );
    }

    #[test]
    fn ensure_items_normalizes_non_array() {
        use serde_json::json;
        assert_eq!(super::ensure_items(json!({})), json!({ "items": [] }));
        assert_eq!(
            super::ensure_items(json!({ "items": null })),
            json!({ "items": [] })
        );
        assert_eq!(
            super::ensure_items(json!({ "items": ["a"] })),
            json!({ "items": ["a"] })
        );
    }
}

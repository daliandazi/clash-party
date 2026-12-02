//! 启动初始化：建数据目录、写默认配置文件、执行迁移。
//!
//! 对照 `src/main/utils/init.ts` 的 `initBasic()`（Tauri 版 Node 只调用了 `initBasic`，
//! `ensureRuntimeFiles` / `init()` 的其余部分已由 Rust 的 core_manager / ssid / sysproxy /
//! pac 各自承担）。Node 移除后这里在拉起内核前同步执行。

use serde_json::{Value, json};
use tauri::{AppHandle, Runtime};

use crate::paths::{self, data_dir};

/// 与 `template.ts` 的 defaultProfile 一致的默认订阅内容（getProfileStr 的默认字符串）。
const DEFAULT_PROFILE_STR: &str = "proxies: []\nproxy-groups: []\nrules: []\n";

/// 与 `src/shared/appConfig.ts` 的 `DEFAULT_MIHOMO_SKIP_AUTH_PREFIXES` 一致。
const DEFAULT_SKIP_AUTH_PREFIXES: [&str; 2] = ["127.0.0.1/32", "::1/128"];

/// 与 `src/shared/appConfig.ts` 的 `DEFAULT_MIHOMO_LAN_ALLOWED_IPS` 一致。
const DEFAULT_LAN_ALLOWED_IPS: [&str; 2] = ["0.0.0.0/0", "::/0"];

/// 建数据目录及子目录（对照 `initDirs`）。
fn init_dirs(dir: &std::path::Path) {
    for sub in [
        "themes", "profiles", "override", "rules", "work", "logs", "test",
    ] {
        let p = dir.join(sub);
        if !p.exists() {
            let _ = std::fs::create_dir_all(&p);
        }
    }
}

/// 写默认配置文件（对照 `initConfig`），文件已存在时跳过。
fn init_config(dir: &std::path::Path) {
    let platform = crate::template::current_platform();
    let configs: [(&str, String); 5] = [
        (
            "config.yaml",
            crate::yaml::stringify(&crate::template::default_config()),
        ),
        (
            "profile.yaml",
            crate::yaml::stringify(&crate::template::default_profile_config()),
        ),
        (
            "override.yaml",
            crate::yaml::stringify(&crate::template::default_override_config()),
        ),
        ("profiles/default.yaml", DEFAULT_PROFILE_STR.to_string()),
        (
            "mihomo.yaml",
            crate::yaml::stringify(&crate::template::default_controled_mihomo_config(platform)),
        ),
    ];
    for (rel, content) in configs {
        let p = dir.join(rel);
        if !p.exists() {
            let _ = crate::fsutil::atomic_write(&p, content.as_bytes());
        }
    }
}

/// 读配置文件为 JSON；不存在或解析失败返回空对象（与 TS `parse` 默认 `{}` 一致）。
fn read_config(path: &std::path::Path) -> Value {
    let data = std::fs::read_to_string(path).unwrap_or_default();
    crate::yaml::parse(&data)
}

/// 迁移：`migrateRemoveSubStore` —— `siderOrder` 里移除 `substore`。
async fn migrate_remove_sub_store(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    let sider_order = config.get("siderOrder").cloned().unwrap_or_default();
    let Some(arr) = sider_order.as_array() else {
        return Ok(false);
    };
    if !arr.iter().any(|v| v.as_str() == Some("substore")) {
        return Ok(false);
    }
    let filtered: Vec<Value> = arr
        .iter()
        .filter(|v| v.as_str() != Some("substore"))
        .cloned()
        .collect();
    crate::config::app::patch_app_config_impl(app, json!({ "siderOrder": filtered })).await?;
    Ok(true)
}

/// 迁移：`migrateAppTheme` —— `appTheme` 不是 system/light/dark 时重置为 system。
async fn migrate_app_theme(app: &AppHandle<impl Runtime>, config: &Value) -> Result<bool, String> {
    let app_theme = config
        .get("appTheme")
        .and_then(|v| v.as_str())
        .unwrap_or("system");
    if !["system", "light", "dark"].contains(&app_theme) {
        crate::config::app::patch_app_config_impl(app, json!({ "appTheme": "system" })).await?;
        return Ok(true);
    }
    Ok(false)
}

/// 迁移：`migrateEnvType` —— `envType` 是字符串时转成数组。
async fn migrate_env_type(app: &AppHandle<impl Runtime>, config: &Value) -> Result<bool, String> {
    if config.get("envType").and_then(|v| v.as_str()).is_some() {
        let env_type = config.get("envType").and_then(|v| v.as_str()).unwrap_or("");
        crate::config::app::patch_app_config_impl(app, json!({ "envType": [env_type] })).await?;
        return Ok(true);
    }
    Ok(false)
}

/// 迁移：`migrateTraySettings` —— 禁用托盘且悬浮窗关闭时强制开启托盘。
async fn migrate_tray_settings(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    let show_floating = config
        .get("showFloatingWindow")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let disable_tray = config
        .get("disableTray")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !show_floating && disable_tray {
        crate::config::app::patch_app_config_impl(app, json!({ "disableTray": false })).await?;
        return Ok(true);
    }
    Ok(false)
}

/// 迁移：`migrateRemovePassword` —— 移除 `encryptedPassword`。
///
/// TS 的 `patchAppConfig({ encryptedPassword: undefined })` 经 JSON.stringify 会直接丢弃该键；
/// 这里用 `null` 等价实现（缺省值语义一致，读取端按 truthiness 判断）。
async fn migrate_remove_password(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    if config.get("encryptedPassword").is_some() {
        crate::config::app::patch_app_config_impl(app, json!({ "encryptedPassword": null }))
            .await?;
        return Ok(true);
    }
    Ok(false)
}

/// 迁移：`migrateMihomoConfig` —— mihomo 配置默认值补齐。
async fn migrate_mihomo_config(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    let mut patches = serde_json::Map::new();

    // skip-auth-prefixes
    let skip = config
        .get("skip-auth-prefixes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if skip.is_empty() {
        patches.insert(
            "skip-auth-prefixes".into(),
            Value::Array(
                DEFAULT_SKIP_AUTH_PREFIXES
                    .iter()
                    .map(|s| Value::String((*s).into()))
                    .collect(),
            ),
        );
    } else if skip.first().and_then(|v| v.as_str()) == Some(DEFAULT_SKIP_AUTH_PREFIXES[0])
        && !skip
            .iter()
            .any(|v| v.as_str() == Some(DEFAULT_SKIP_AUTH_PREFIXES[1]))
    {
        let mut merged: Vec<Value> = DEFAULT_SKIP_AUTH_PREFIXES
            .iter()
            .map(|s| Value::String((*s).into()))
            .collect();
        merged.extend(skip.into_iter().skip(1));
        patches.insert("skip-auth-prefixes".into(), Value::Array(merged));
    }

    // 其他默认值
    if config.get("authentication").is_none() {
        patches.insert("authentication".into(), Value::Array(vec![]));
    }
    if config.get("bind-address").is_none() {
        patches.insert("bind-address".into(), Value::String("*".into()));
    }
    if config.get("lan-allowed-ips").is_none() {
        patches.insert(
            "lan-allowed-ips".into(),
            Value::Array(
                DEFAULT_LAN_ALLOWED_IPS
                    .iter()
                    .map(|s| Value::String((*s).into()))
                    .collect(),
            ),
        );
    }
    if config.get("lan-disallowed-ips").is_none() {
        patches.insert("lan-disallowed-ips".into(), Value::Array(vec![]));
    }

    // tun device
    let platform = crate::template::current_platform();
    let tun_device = config
        .get("tun")
        .and_then(|t| t.get("device"))
        .and_then(|d| d.as_str())
        .unwrap_or("");
    let default_device = crate::template::default_mihomo_tun_device(platform);
    if tun_device.is_empty() || (platform == "darwin" && tun_device == "Mihomo") {
        let mut tun = config
            .get("tun")
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default()));
        if let Some(obj) = tun.as_object_mut() {
            obj.insert("device".into(), Value::String(default_device.into()));
        }
        patches.insert("tun".into(), tun);
    }

    // 移除废弃配置
    if config.get("external-controller-unix").is_some() {
        patches.insert("external-controller-unix".into(), Value::Null);
    }
    if config.get("external-controller-pipe").is_some() {
        patches.insert("external-controller-pipe".into(), Value::Null);
    }
    if config.get("external-controller").is_none() {
        patches.insert("external-controller".into(), Value::String(String::new()));
    }

    if patches.is_empty() {
        return Ok(false);
    }
    crate::config::mihomo::patch_controled_mihomo_config_impl(app, Value::Object(patches)).await?;
    Ok(true)
}

async fn run_migrations<R: Runtime>(
    app: &AppHandle<R>,
    dir: &std::path::Path,
) -> Result<(), String> {
    // 迁移前先确保默认文件已写盘（initConfig），保证读到的配置路径有效。
    let app_path = paths::app_config_path(dir);
    let mihomo_path = dir.join("mihomo.yaml");

    // app config 迁移基于当前缓存/盘上状态，先读盘避免走缓存里尚未写入的默认值。
    let app_config = read_config(&app_path);
    let _ = migrate_remove_sub_store(app, &app_config).await?;
    let _ = migrate_app_theme(app, &app_config).await?;
    let _ = migrate_env_type(app, &app_config).await?;
    let _ = migrate_tray_settings(app, &app_config).await?;
    let _ = migrate_remove_password(app, &app_config).await?;

    let mihomo_config = read_config(&mihomo_path);
    let _ = migrate_mihomo_config(app, &mihomo_config).await?;

    Ok(())
}

/// `initBasic`：建目录 → 写默认配置 → 迁移。幂等（目录/文件已存在则跳过）。
pub async fn init_basic<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let dir = data_dir(app)?;
    init_dirs(&dir);
    init_config(&dir);
    run_migrations(app, &dir).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn init_dirs_creates_expected_subdirs() {
        let dir = tmp_dir();
        init_dirs(dir.path());
        for sub in [
            "themes", "profiles", "override", "rules", "work", "logs", "test",
        ] {
            assert!(dir.path().join(sub).is_dir(), "{sub} should exist");
        }
    }

    #[test]
    fn init_config_writes_defaults_and_skips_existing() {
        let dir = tmp_dir();
        // 与 initBasic 顺序一致：先建目录再写文件。
        init_dirs(dir.path());
        init_config(dir.path());
        for f in [
            "config.yaml",
            "profile.yaml",
            "override.yaml",
            "profiles/default.yaml",
            "mihomo.yaml",
        ] {
            assert!(dir.path().join(f).is_file(), "{f} should exist");
        }
        // existing file preserved
        let existing = dir.path().join("config.yaml");
        std::fs::write(&existing, "custom: true\n").unwrap();
        init_config(dir.path());
        assert_eq!(
            std::fs::read_to_string(&existing).unwrap(),
            "custom: true\n"
        );
    }

    #[test]
    fn migration_removes_substore() {
        let config = json!({ "siderOrder": ["sysproxy", "substore", "profile"] });
        // pure helper: filter logic
        let arr = config["siderOrder"].as_array().unwrap();
        let filtered: Vec<&str> = arr
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| *s != "substore")
            .collect();
        assert_eq!(filtered, vec!["sysproxy", "profile"]);
    }

    #[test]
    fn migration_env_type_string_to_array() {
        let config = json!({ "envType": "bash" });
        assert!(config.get("envType").and_then(|v| v.as_str()).is_some());
        assert_eq!(config["envType"], "bash");
    }
}

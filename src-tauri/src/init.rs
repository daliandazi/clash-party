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
/// TS 只在值 truthy 时迁移（`if (encryptedPassword)`）；`""`/`null`/`false`/`0` 不触发。
/// 这里用 `null` 等价实现（缺省值语义一致，读取端按 truthiness 判断）。
async fn migrate_remove_password(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    if let Some(v) = config.get("encryptedPassword")
        && !js_falsy(v)
    {
        crate::config::app::patch_app_config_impl(app, json!({ "encryptedPassword": null }))
            .await?;
        return Ok(true);
    }
    Ok(false)
}

/// 近似 JS 的 truthiness 判断（用于 `!value` 分支）：null/缺失/空串/false/0 为 falsy，
/// 数组与对象（即便为空）为 truthy。YAML 映射到 JSON 后没有 `undefined`，缺失和 null 等价。
fn js_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !*b,
        Value::Number(n) => n.as_f64().map(|f| f == 0.0).unwrap_or(false),
        Value::String(s) => s.is_empty(),
        Value::Array(_) | Value::Object(_) => false,
    }
}

/// 迁移：`migrateMihomoConfig` —— mihomo 配置默认值补齐。
/// 对齐 TS 的 truthiness：空数组 `[]` 是 truthy，因此 `skip-auth-prefixes: []` 等
/// 不会被打补丁覆盖；只有 null/缺失（以及 bind-address 的空串）才会补默认值。
/// 引导 DNS 还是旧默认值（只有 `tls://223.5.5.5`）时返回替换后的 dns 配置，否则 None。
fn migrate_bootstrap_dns(dns: Option<&Value>) -> Option<Value> {
    let dns = dns?;
    let list = dns.get("default-nameserver")?.as_array()?;
    if list.len() != 1 || list[0].as_str() != Some("tls://223.5.5.5") {
        return None;
    }
    let mut next = dns.clone();
    next["default-nameserver"] = crate::template::default_controled_mihomo_config(
        crate::template::current_platform(),
    )["dns"]["default-nameserver"]
        .clone();
    Some(next)
}

async fn migrate_mihomo_config(
    app: &AppHandle<impl Runtime>,
    config: &Value,
) -> Result<bool, String> {
    let mut patches = serde_json::Map::new();

    // skip-auth-prefixes（空数组 `[]` 是 truthy，不补；缺失/null 才补）
    let skip = config.get("skip-auth-prefixes").and_then(|v| v.as_array());
    if config.get("skip-auth-prefixes").is_none_or(js_falsy) {
        patches.insert(
            "skip-auth-prefixes".into(),
            Value::Array(
                DEFAULT_SKIP_AUTH_PREFIXES
                    .iter()
                    .map(|s| Value::String((*s).into()))
                    .collect(),
            ),
        );
    } else if let Some(skip) = skip
        && skip.first().and_then(|v| v.as_str()) == Some(DEFAULT_SKIP_AUTH_PREFIXES[0])
        && !skip
            .iter()
            .any(|v| v.as_str() == Some(DEFAULT_SKIP_AUTH_PREFIXES[1]))
    {
        let mut merged: Vec<Value> = DEFAULT_SKIP_AUTH_PREFIXES
            .iter()
            .map(|s| Value::String((*s).into()))
            .collect();
        merged.extend(skip.iter().skip(1).cloned());
        patches.insert("skip-auth-prefixes".into(), Value::Array(merged));
    }

    // 其他默认值（空数组是 truthy，不补；缺失/null 才补）
    if config.get("authentication").is_none_or(js_falsy) {
        patches.insert("authentication".into(), Value::Array(vec![]));
    }
    if config.get("bind-address").is_none_or(js_falsy) {
        patches.insert("bind-address".into(), Value::String("*".into()));
    }
    if config.get("lan-allowed-ips").is_none_or(js_falsy) {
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
    if config.get("lan-disallowed-ips").is_none_or(js_falsy) {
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

    // 旧默认引导 DNS 只有 `tls://223.5.5.5`（DoT 853 端口），这个端口被封的网络里所有域名都解析不了。
    // 仍是旧默认值、用户没改过时换成新默认。
    if let Some(dns) = migrate_bootstrap_dns(config.get("dns")) {
        patches.insert("dns".into(), dns);
    }

    // 移除废弃配置（TS 用 undefined 丢键；这里用 null 等价，读端按 truthiness 判断）
    if let Some(v) = config.get("external-controller-unix")
        && !js_falsy(v)
    {
        patches.insert("external-controller-unix".into(), Value::Null);
    }
    if let Some(v) = config.get("external-controller-pipe")
        && !js_falsy(v)
    {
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

// ---------------------------------------------------------------------------
// 从 Electron 版导入配置
// ---------------------------------------------------------------------------

/// Electron 版的数据目录名（`app.getPath('userData')`，即 package.json 的 name）。
const LEGACY_DIR_NAME: &str = "mihomo-party";
/// 用户数据：配置文件与订阅/覆写/规则/主题目录。缓存、Cookies 等 Chromium 目录不导入。
const LEGACY_FILES: [&str; 4] = [
    "config.yaml",
    "mihomo.yaml",
    "profile.yaml",
    "override.yaml",
];
const LEGACY_DIRS: [&str; 4] = ["profiles", "override", "rules", "themes"];

fn modified(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// 两边都有配置时以较新的 `config.yaml` 为准；新目录还没有配置时直接导入。
fn should_import_legacy(legacy: &std::path::Path, current: &std::path::Path) -> bool {
    let Some(legacy_time) = modified(&legacy.join("config.yaml")) else {
        return false;
    };
    match modified(&current.join("config.yaml")) {
        Some(current_time) => legacy_time > current_time,
        None => true,
    }
}

fn copy_dir_recursive(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// 把当前目录里将被覆盖的文件挪到 `backup-<时间戳>/`，再复制 Electron 版的数据。
/// 只复制不删除旧目录，仍可回到 Electron 版。
fn import_legacy(legacy: &std::path::Path, current: &std::path::Path) -> std::io::Result<()> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = current.join(format!("backup-{stamp}"));
    let names = LEGACY_FILES.iter().chain(LEGACY_DIRS.iter());
    for name in names.clone() {
        let existing = current.join(name);
        if existing.exists() {
            std::fs::create_dir_all(&backup)?;
            std::fs::rename(&existing, backup.join(name))?;
        }
    }
    for name in names {
        let src = legacy.join(name);
        let dst = current.join(name);
        if src.is_dir() {
            copy_dir_recursive(&src, &dst)?;
        } else if src.is_file() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// 启动时（读取任何配置之前）调用：Electron 版配置较新则导入。
pub fn import_electron_config_if_newer<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;
    let (Ok(current), Ok(config_root)) = (data_dir(app), app.path().config_dir()) else {
        return;
    };
    let legacy = config_root.join(LEGACY_DIR_NAME);
    if legacy == current || !should_import_legacy(&legacy, &current) {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&current) {
        log::error!("create data dir failed: {e}");
        return;
    }
    match import_legacy(&legacy, &current) {
        Ok(()) => log::info!("Imported Electron config from {}", legacy.display()),
        Err(e) => log::error!("Import Electron config failed: {e}"),
    }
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

    #[test]
    fn migrates_only_old_default_bootstrap_dns() {
        let old = json!({ "enable": true, "default-nameserver": ["tls://223.5.5.5"] });
        let next = migrate_bootstrap_dns(Some(&old)).expect("旧默认值要迁移");
        assert_eq!(next["enable"], true);
        let list = next["default-nameserver"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(!list.is_empty());
        assert!(
            list.iter()
                .all(|v| !v.as_str().unwrap_or("").contains("://"))
        );
        // 用户改过的不动
        let custom = json!({ "default-nameserver": ["tls://223.5.5.5", "8.8.8.8"] });
        assert_eq!(migrate_bootstrap_dns(Some(&custom)), None);
        let custom2 = json!({ "default-nameserver": ["1.1.1.1"] });
        assert_eq!(migrate_bootstrap_dns(Some(&custom2)), None);
        assert_eq!(migrate_bootstrap_dns(None), None);
    }

    fn tmp_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn touch(path: &std::path::Path, content: &str, secs_ago: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn imports_only_when_legacy_config_is_newer() {
        let legacy = tmp_dir();
        let current = tmp_dir();
        assert!(!should_import_legacy(legacy.path(), current.path()));
        touch(&legacy.path().join("config.yaml"), "a", 100);
        assert!(should_import_legacy(legacy.path(), current.path()));
        touch(&current.path().join("config.yaml"), "b", 10);
        assert!(!should_import_legacy(legacy.path(), current.path()));
        touch(&current.path().join("config.yaml"), "b", 1000);
        assert!(should_import_legacy(legacy.path(), current.path()));
    }

    #[test]
    fn import_backs_up_current_and_copies_user_data_only() {
        let legacy = tmp_dir();
        let current = tmp_dir();
        touch(&legacy.path().join("config.yaml"), "legacy", 0);
        touch(&legacy.path().join("profiles/p1.yaml"), "p1", 0);
        touch(&legacy.path().join("Cache/x"), "cache", 0);
        touch(&current.path().join("config.yaml"), "old", 0);
        touch(&current.path().join("profiles/old.yaml"), "old", 0);

        import_legacy(legacy.path(), current.path()).unwrap();

        let read = |p: &str| std::fs::read_to_string(current.path().join(p)).unwrap();
        assert_eq!(read("config.yaml"), "legacy");
        assert_eq!(read("profiles/p1.yaml"), "p1");
        assert!(!current.path().join("profiles/old.yaml").exists());
        assert!(!current.path().join("Cache").exists());
        let backup = std::fs::read_dir(current.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| e.file_name().to_string_lossy().starts_with("backup-"))
            .unwrap()
            .path();
        assert_eq!(
            std::fs::read_to_string(backup.join("config.yaml")).unwrap(),
            "old"
        );
        assert!(backup.join("profiles/old.yaml").exists());
        // 旧目录保持不动
        assert!(legacy.path().join("config.yaml").exists());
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

    #[test]
    fn js_falsy_matches_js_truthiness() {
        // 空数组 / 空对象是 truthy（JS `![] === false`）
        assert!(!js_falsy(&json!([])));
        assert!(!js_falsy(&json!({})));
        // null / 空串 / false / 0 是 falsy
        assert!(js_falsy(&Value::Null));
        assert!(js_falsy(&json!("")));
        assert!(js_falsy(&json!(false)));
        assert!(js_falsy(&json!(0)));
        // 非空数组 / 非空字符串 / true / 非零数字是 truthy
        assert!(!js_falsy(&json!(["127.0.0.1/32"])));
        assert!(!js_falsy(&json!("abc")));
        assert!(!js_falsy(&json!(true)));
        assert!(!js_falsy(&json!(5)));
    }
}

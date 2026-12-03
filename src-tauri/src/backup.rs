//! 备份 / WebDAV / Gist 无关的本地与远端备份，语义对照 `src/main/resolve/backup.ts`
//! （L3 part B）。
//!
//! zip 布局与 TS `createBackupZip` 完全一致：四个配置文件 + `themes`/`profiles`/
//! `override`/`rules` 目录。WebDAV 客户端用 reqwest 直接实现（MKCOL/PUT/PROPFIND/GET/
//! DELETE），cron 调度用 `cron` crate（与 TS croner 相同语义）。本地导出/导入走
//! tauri-plugin-dialog。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::DialogExt;

const DEFAULT_WEBDAV_DIR: &str = "clash-party";
const BACKUP_CLEANUP_DELAY_MS: u64 = 500;
const WEBDAV_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// 纯逻辑：设备名清理 / 前缀 / zip 文件名
// ---------------------------------------------------------------------------

/// `sanitizeDeviceNameForFilename`：对照 TS 逐字符移植。
fn sanitize_device_name_for_filename(name: &str) -> String {
    // 1. 去掉控制字符（charCode < 32）
    let without_control: String = name.chars().filter(|c| (*c as u32) >= 32).collect();
    // 2. JS trim()：去掉首尾空白（含各种 unicode 空白）
    let trimmed = without_control.trim();

    // 3. replace(/[<>:"/\\|?*]/g, '-')：每个特殊字符换成 '-'
    // 4. replace(/\s+/g, '-')：每段空白换成单个 '-'
    // 5. replace(/-+/g, '-')：每段 '-' 换成单个 '-'
    // 6. replace(/^-+|-+$/g, '')：去首尾 '-'
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_was_dash = false;
    for c in trimmed.chars() {
        if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_whitespace() {
            if !prev_was_dash && !out.is_empty() {
                out.push('-');
                prev_was_dash = true;
            }
        } else {
            out.push(c);
            prev_was_dash = false;
        }
    }
    let stripped = out.trim_matches('-').to_string();
    if stripped.is_empty() {
        "unknown-device".to_string()
    } else {
        stripped
    }
}

/// `getWebDAVBackupPrefix`：`{platform}_{sanitized hostname}`。
fn webdav_backup_prefix(platform: &str, hostname: &str) -> String {
    format!("{platform}_{}", sanitize_device_name_for_filename(hostname))
}

/// 把 `YYYY-MM-DD_HH-mm-ss` 时间戳解析为可比较的排序键（对照 TS 的 localeCompare）。
fn backup_timestamp_key(basename: &str) -> String {
    // 匹配 `_(\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2})\.zip` 结尾。
    let stem = basename.strip_suffix(".zip").unwrap_or(basename);
    // 时间戳固定 19 字符，且必须以 `_` 开头。
    if stem.len() < 20 {
        return String::new();
    }
    let (prefix, ts) = stem.split_at(stem.len() - 19);
    if !prefix.ends_with('_') {
        return String::new();
    }
    if looks_like_timestamp(ts) {
        ts.to_string()
    } else {
        String::new()
    }
}

/// 判断 19 字符串是否为 `YYYY-MM-DD_HH-mm-ss`。
fn looks_like_timestamp(ts: &str) -> bool {
    let b = ts.as_bytes();
    b.len() == 19
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'_'
        && b[13] == b'-'
        && b[16] == b'-'
        && ts
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// WebDAV 地址拼接：把相对路径拼到 base URL 上（base 无尾斜杠）。
fn join_url(base: &str, path: &str) -> String {
    let base = base.trim_end_matches('/');
    let path = path.trim_start_matches('/');
    if path.is_empty() {
        base.to_string()
    } else {
        format!("{base}/{path}")
    }
}

// ---------------------------------------------------------------------------
// zip 打包 / 解包
// ---------------------------------------------------------------------------

/// `createBackupZip`：把配置文件和四个目录打进 zip，返回字节。
fn create_backup_zip(data_dir: &Path) -> Result<Vec<u8>, String> {
    use zip::write::SimpleFileOptions;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();

    let files = [
        data_dir.join("config.yaml"),
        data_dir.join("mihomo.yaml"),
        data_dir.join("profile.yaml"),
        data_dir.join("override.yaml"),
    ];
    for file in files {
        if file.is_file() {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("invalid backup file name: {}", file.display()))?;
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            writer
                .start_file(name, options)
                .map_err(|e| format!("zip: {e}"))?;
            writer.write_all(&bytes).map_err(|e| format!("zip: {e}"))?;
        }
    }

    let folders = [
        (data_dir.join("themes"), "themes"),
        (data_dir.join("profiles"), "profiles"),
        (data_dir.join("override"), "override"),
        (data_dir.join("rules"), "rules"),
    ];
    for (path, name) in folders {
        if path.is_dir() {
            add_folder_recursive(&mut writer, options, &path, name)?;
        }
    }

    let cursor = writer.finish().map_err(|e| format!("zip: {e}"))?;
    Ok(cursor.into_inner())
}

fn add_folder_recursive<W: Write + std::io::Seek>(
    writer: &mut zip::ZipWriter<W>,
    options: zip::write::SimpleFileOptions,
    dir: &Path,
    prefix: &str,
) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();

    for entry in entries {
        let name = entry
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("invalid backup entry: {}", entry.display()))?;
        let zip_name = format!("{prefix}/{name}");
        if entry.is_dir() {
            add_folder_recursive(writer, options, &entry, &zip_name)?;
        } else if entry.is_file() {
            let bytes = std::fs::read(&entry).map_err(|e| format!("{}: {e}", entry.display()))?;
            // 目录条目（可选，与 adm-zip 不写显式 dir 条目一致）
            writer
                .start_file(zip_name, options)
                .map_err(|e| format!("zip: {e}"))?;
            writer.write_all(&bytes).map_err(|e| format!("zip: {e}"))?;
        }
    }
    Ok(())
}

/// `zip.extractAllTo(dataDir, true)`：解包覆盖。
fn extract_zip(zip_data: &[u8], data_dir: &Path) -> Result<(), String> {
    let cursor = std::io::Cursor::new(zip_data);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("zip open: {e}"))?;

    // 逐个条目写入，覆盖已存在的文件（adm-zip extractAllTo overwrite=true）。
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {i}: {e}"))?;
        let Some(name) = file.enclosed_name() else {
            continue;
        };
        let name = name.to_path_buf();
        if file.is_dir() {
            continue;
        }
        let dest = data_dir.join(name);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut out =
            std::fs::File::create(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        std::io::copy(&mut file, &mut out).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// WebDAV 客户端
// ---------------------------------------------------------------------------

struct WebdavContext {
    base_url: String,
    webdav_dir: String,
    webdav_max_backups: u64,
    username: String,
    password: String,
    ignore_cert: bool,
}

/// `getWebDAVClient`：读 webdav* 配置。
async fn get_webdav_context<R: Runtime>(app: &AppHandle<R>) -> Result<WebdavContext, String> {
    let cfg = crate::config::app::get_app_config_impl(app, false).await?;
    Ok(WebdavContext {
        base_url: cfg
            .get("webdavUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        webdav_dir: cfg
            .get("webdavDir")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_WEBDAV_DIR.to_string()),
        webdav_max_backups: cfg
            .get("webdavMaxBackups")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        username: cfg
            .get("webdavUsername")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        password: cfg
            .get("webdavPassword")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        ignore_cert: cfg
            .get("webdavIgnoreCert")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    })
}

fn webdav_client(ctx: &WebdavContext) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder().timeout(WEBDAV_TIMEOUT);
    // 只连远程 WebDAV 服务，不走系统代理
    builder = builder.no_proxy();
    if ctx.ignore_cert {
        builder = builder.danger_accept_invalid_certs(true);
    }
    builder
        .build()
        .map_err(|e| format!("build webdav client: {e}"))
}

/// 给请求补上 basic auth（对照 TS webdav client 的 username/password）。
fn apply_auth(request: reqwest::RequestBuilder, ctx: &WebdavContext) -> reqwest::RequestBuilder {
    if !ctx.username.is_empty() || !ctx.password.is_empty() {
        request.basic_auth(&ctx.username, Some(&ctx.password))
    } else {
        request
    }
}

/// `createDirectory`（MKCOL，忽略错误）。
async fn webdav_create_directory(client: &reqwest::Client, ctx: &WebdavContext, url: &str) {
    let _ = apply_auth(
        client.request(reqwest::Method::from_bytes(b"MKCOL").unwrap(), url),
        ctx,
    )
    .send()
    .await;
}

/// `deleteFile`（DELETE，非 2xx 报错）。
async fn webdav_http_delete(
    client: &reqwest::Client,
    ctx: &WebdavContext,
    url: &str,
) -> Result<(), String> {
    let resp = apply_auth(client.delete(url), ctx)
        .send()
        .await
        .map_err(|e| format!("WebDAV delete failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV delete failed: status {}",
            resp.status().as_u16()
        ));
    }
    Ok(())
}

/// `putFileContents`（PUT，Content-Type octet-stream）。
async fn webdav_put(
    client: &reqwest::Client,
    ctx: &WebdavContext,
    url: &str,
    data: &[u8],
) -> Result<(), String> {
    let resp = apply_auth(client.put(url), ctx)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .body(data.to_vec())
        .send()
        .await
        .map_err(|e| format!("WebDAV put failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV put failed: status {}",
            resp.status().as_u16()
        ));
    }
    Ok(())
}

/// `getFileContents`（GET，返回字节）。
async fn webdav_get(
    client: &reqwest::Client,
    ctx: &WebdavContext,
    url: &str,
) -> Result<Vec<u8>, String> {
    let resp = apply_auth(client.get(url), ctx)
        .send()
        .await
        .map_err(|e| format!("WebDAV get failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV get failed: status {}",
            resp.status().as_u16()
        ));
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| format!("WebDAV get body failed: {e}"))
}

/// `getDirectoryContents`（PROPFIND Depth:1），返回每个响应项的 href（解码后）。
async fn webdav_propfind_names(
    client: &reqwest::Client,
    ctx: &WebdavContext,
    url: &str,
) -> Result<Vec<String>, String> {
    // 与 TS joinURL(remoteURL, encodePath(remotePath), "/") 一致，目录以 "/" 结尾。
    let dir_url = format!("{}/", url.trim_end_matches('/'));
    let resp = apply_auth(
        client.request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), dir_url),
        ctx,
    )
    .header(reqwest::header::ACCEPT, "text/plain,application/xml")
    .header("Depth", "1")
    .send()
    .await
    .map_err(|e| format!("WebDAV propfind failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV propfind failed: status {}",
            resp.status().as_u16()
        ));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("WebDAV propfind body failed: {e}"))?;
    parse_propfind_hrefs(&body)
}

/// 从多状态 XML 里提取 `<d:href>`（D 与默认命名空间都处理），返回译码后的文件名。
fn parse_propfind_hrefs(xml: &str) -> Result<Vec<String>, String> {
    // 极简解析：抓取每个 <href> 的内容（不区分命名空间前缀）。
    let mut out = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(start) = rest.find("<href") {
        rest = &rest[start + 5..];
        let Some(gt) = rest.find('>') else { break };
        let after = &rest[gt + 1..];
        let Some(end) = after.find("</href") else {
            break;
        };
        let content = after[..end].trim().to_string();
        // 解码 URL 编码与基本实体
        let decoded = decode_href(&content);
        // 只保留文件名（去掉父路径前缀）
        if !decoded.is_empty() {
            out.push(decoded);
        }
        rest = &after[end + 6..];
    }
    Ok(out)
}

fn decode_href(href: &str) -> String {
    let mut out = String::with_capacity(href.len());
    let bytes = href.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push(((h << 4) | l) as u8 as char);
                        i += 3;
                    }
                    _ => {
                        out.push('%');
                        i += 1;
                    }
                }
            }
            b'&' => {
                // 处理 &amp; 等
                if href[i..].starts_with("&amp;") {
                    out.push('&');
                    i += 5;
                } else if href[i..].starts_with("&lt;") {
                    out.push('<');
                    i += 4;
                } else if href[i..].starts_with("&gt;") {
                    out.push('>');
                    i += 4;
                } else {
                    out.push('&');
                    i += 1;
                }
            }
            b => {
                out.push(b as char);
                i += 1;
            }
        }
    }
    out
}

/// 从 href 里取 basename（与 TS `file.basename` 一致）。
fn href_basename(href: &str) -> String {
    let href = href.trim_end_matches('/');
    let name = href.rsplit('/').next().unwrap_or(href);
    name.to_string()
}

/// 过滤出 zip 备份文件名（对照 TS `getDirectoryContents(dir, { glob: '*.zip' })`）。
/// 排除目录本身、子目录与任何非 zip 文件。
fn zip_backup_basenames(hrefs: &[String]) -> Vec<String> {
    hrefs
        .iter()
        .map(|h| href_basename(h))
        .filter(|b| b.ends_with(".zip"))
        .collect()
}

// ---------------------------------------------------------------------------
// WebDAV 备份操作
// ---------------------------------------------------------------------------

/// `webdavBackup`。
pub async fn webdav_backup<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let ctx = get_webdav_context(app).await?;
    let dir = crate::paths::data_dir(app)?;
    let zip = create_backup_zip(&dir)?;

    let now = chrono::Local::now();
    let timestamp = now.format("%Y-%m-%d_%H-%M-%S").to_string();

    let hostname = gethostname::gethostname().to_string_lossy().into_owned();
    let prefix = webdav_backup_prefix(crate::config::platform(), &hostname);
    let zip_filename = format!("{prefix}_{timestamp}.zip");

    let client = webdav_client(&ctx)?;
    webdav_create_directory(&client, &ctx, &join_url(&ctx.base_url, &ctx.webdav_dir)).await;

    let target = join_url(
        &ctx.base_url,
        &format!("{}/{}", ctx.webdav_dir, zip_filename),
    );
    webdav_put(&client, &ctx, &target, &zip).await?;

    if ctx.webdav_max_backups > 0
        && let Err(e) = cleanup_old_backups(&ctx, &client, &prefix).await
    {
        log::warn!("[Backup] Failed to clean up old backup files: {e}");
    }

    Ok(true)
}

async fn cleanup_old_backups(
    ctx: &WebdavContext,
    client: &reqwest::Client,
    prefix: &str,
) -> Result<(), String> {
    let dir_url = join_url(&ctx.base_url, &ctx.webdav_dir);
    let names = webdav_propfind_names(client, ctx, &dir_url).await?;

    let mut current_platform: Vec<String> = zip_backup_basenames(&names)
        .into_iter()
        .filter(|b| b.starts_with(&format!("{prefix}_")))
        .collect();

    // 按时间戳降序（对照 TS sort desc）
    current_platform.sort_by(|a, b| {
        backup_timestamp_key(b)
            .cmp(&backup_timestamp_key(a))
            .then_with(|| b.cmp(a))
    });

    if current_platform.len() as u64 > ctx.webdav_max_backups {
        let to_delete: Vec<String> = current_platform
            .iter()
            .skip(ctx.webdav_max_backups as usize)
            .cloned()
            .collect();
        for (i, file) in to_delete.iter().enumerate() {
            let url = join_url(&ctx.base_url, &format!("{}/{}", ctx.webdav_dir, file));
            webdav_http_delete(client, ctx, &url).await?;
            if i < to_delete.len() - 1 {
                tokio::time::sleep(Duration::from_millis(BACKUP_CLEANUP_DELAY_MS)).await;
            }
        }
    }
    Ok(())
}

/// `webdavRestore`。
pub async fn webdav_restore<R: Runtime>(app: &AppHandle<R>, filename: &str) -> Result<(), String> {
    let ctx = get_webdav_context(app).await?;
    let dir = crate::paths::data_dir(app)?;
    let client = webdav_client(&ctx)?;
    let url = join_url(&ctx.base_url, &format!("{}/{}", ctx.webdav_dir, filename));
    let zip_data = webdav_get(&client, &ctx, &url).await?;
    extract_zip(&zip_data, &dir)
}

/// `listWebdavBackups`。
pub async fn list_webdav_backups<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<String>, String> {
    let ctx = get_webdav_context(app).await?;
    let client = webdav_client(&ctx)?;
    let dir_url = join_url(&ctx.base_url, &ctx.webdav_dir);
    let names = webdav_propfind_names(&client, &ctx, &dir_url).await?;
    Ok(zip_backup_basenames(&names))
}

/// `webdavDelete`。
pub async fn webdav_delete<R: Runtime>(app: &AppHandle<R>, filename: &str) -> Result<(), String> {
    let ctx = get_webdav_context(app).await?;
    let client = webdav_client(&ctx)?;
    let url = join_url(&ctx.base_url, &format!("{}/{}", ctx.webdav_dir, filename));
    webdav_http_delete(&client, &ctx, &url).await
}

// ---------------------------------------------------------------------------
// WebDAV 定时备份（cron）
// ---------------------------------------------------------------------------

struct BackupScheduler {
    /// 当前 cron 任务的取消句柄。
    cancel: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

fn scheduler() -> &'static BackupScheduler {
    static S: std::sync::OnceLock<BackupScheduler> = std::sync::OnceLock::new();
    S.get_or_init(|| BackupScheduler {
        cancel: Mutex::new(None),
    })
}

async fn spawn_backup_cron(cron_expr: &str) -> Result<(), String> {
    let schedule: cron::Schedule = cron_expr
        .parse()
        .map_err(|e| format!("invalid webdavBackupCron: {e}"))?;
    let app = crate::events::latest_app_handle().ok_or_else(|| "No app handle".to_string())?;
    let cron_owned = cron_expr.to_string();

    let handle = tauri::async_runtime::spawn(async move {
        loop {
            let next = schedule.upcoming(chrono::Utc).next();
            let Some(next) = next else {
                break;
            };
            let d = (next - chrono::Utc::now())
                .to_std()
                .unwrap_or(Duration::from_secs(1));
            tokio::time::sleep(d).await;
            match webdav_backup(&app).await {
                Ok(_) => log::info!("[Backup] WebDAV backup completed successfully via cron job"),
                Err(e) => log::error!("[Backup] Failed to execute WebDAV backup via cron job: {e}"),
            }
            let _ = &cron_owned;
        }
    });

    *scheduler().cancel.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    log::info!("[Backup] WebDAV backup scheduler initialized with cron: {cron_expr}");
    Ok(())
}

/// `initWebdavBackupScheduler`：按 `webdavBackupCron` 启动或停止定时任务。
pub async fn init_webdav_backup_scheduler<R: Runtime>(app: &AppHandle<R>) {
    // 先停掉现有任务
    stop_webdav_backup_scheduler();

    let cron_expr = match crate::config::app::get_app_config_impl(app, false).await {
        Ok(cfg) => cfg
            .get("webdavBackupCron")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        Err(_) => String::new(),
    };

    if cron_expr.is_empty() {
        log::info!("[Backup] WebDAV backup scheduler disabled (no cron expression configured)");
        return;
    }

    if let Err(e) = spawn_backup_cron(&cron_expr).await {
        log::error!("[Backup] Failed to initialize WebDAV backup scheduler: {e}");
    }
}

/// `stopWebdavBackupScheduler`。
pub fn stop_webdav_backup_scheduler() {
    if let Some(handle) = scheduler()
        .cancel
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        handle.abort();
    }
}

/// `reinitScheduler`。
pub async fn reinit_webdav_backup_scheduler<R: Runtime>(app: &AppHandle<R>) {
    log::info!("[Backup] Reinitializing WebDAV backup scheduler...");
    stop_webdav_backup_scheduler();
    init_webdav_backup_scheduler(app).await;
    log::info!("[Backup] WebDAV backup scheduler reinitialized successfully");
}

// ---------------------------------------------------------------------------
// 本地导出 / 导入
// ---------------------------------------------------------------------------

/// `exportLocalBackup`。
pub async fn export_local_backup<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let dir = crate::paths::data_dir(app)?;
    let zip = create_backup_zip(&dir)?;

    let now = chrono::Local::now();
    let zip_filename = format!("clash-party-backup-{}.zip", now.format("%Y-%m-%d_%H-%M-%S"));

    let lang = crate::config::app::get_app_config_impl(app, false)
        .await
        .map(|c| {
            c.get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN")
                .to_string()
        })
        .unwrap_or_else(|_| "zh-CN".to_string());
    let title = crate::i18n::t(&lang, "localBackup.export.title");

    let dialog = app
        .dialog()
        .file()
        .set_title(title)
        .set_file_name(zip_filename)
        .add_filter("ZIP Files", &["zip"])
        .add_filter("All Files", &["*"]);

    let Some(path) = dialog.blocking_save_file() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    crate::fsutil::atomic_write(&path, &zip)?;
    log::info!("[Backup] Local backup exported to: {}", path.display());
    Ok(true)
}

/// `importLocalBackup`。
pub async fn import_local_backup<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let lang = crate::config::app::get_app_config_impl(app, false)
        .await
        .map(|c| {
            c.get("language")
                .and_then(|v| v.as_str())
                .unwrap_or("zh-CN")
                .to_string()
        })
        .unwrap_or_else(|_| "zh-CN".to_string());
    let title = crate::i18n::t(&lang, "localBackup.import.title");

    let dialog = app
        .dialog()
        .file()
        .set_title(title)
        .add_filter("ZIP Files", &["zip"])
        .add_filter("All Files", &["*"]);

    let Some(path) = dialog.blocking_pick_file() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let zip_data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = crate::paths::data_dir(app)?;
    extract_zip(&zip_data, &dir)?;
    log::info!("[Backup] Local backup imported from: {}", path.display());
    Ok(true)
}

// ---------------------------------------------------------------------------
// Tauri 命令
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn webdav_backup_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    webdav_backup(&app).await
}

#[tauri::command]
pub async fn webdav_restore_cmd<R: Runtime>(
    app: AppHandle<R>,
    filename: String,
) -> Result<(), String> {
    webdav_restore(&app, &filename).await
}

#[tauri::command]
pub async fn list_webdav_backups_cmd<R: Runtime>(app: AppHandle<R>) -> Result<Vec<String>, String> {
    list_webdav_backups(&app).await
}

#[tauri::command]
pub async fn webdav_delete_cmd<R: Runtime>(
    app: AppHandle<R>,
    filename: String,
) -> Result<(), String> {
    webdav_delete(&app, &filename).await
}

#[tauri::command]
pub async fn reinit_webdav_backup_scheduler_cmd<R: Runtime>(
    app: AppHandle<R>,
) -> Result<(), String> {
    reinit_webdav_backup_scheduler(&app).await;
    Ok(())
}

#[tauri::command]
pub async fn export_local_backup_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    export_local_backup(&app).await
}

#[tauri::command]
pub async fn import_local_backup_cmd<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    import_local_backup(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_device_name() {
        assert_eq!(sanitize_device_name_for_filename("My Mac"), "My-Mac");
        assert_eq!(sanitize_device_name_for_filename("a/b:c*?"), "a-b-c");
        assert_eq!(sanitize_device_name_for_filename("   "), "unknown-device");
        assert_eq!(sanitize_device_name_for_filename(""), "unknown-device");
    }

    #[test]
    fn prefixes_use_platform_and_sanitized_hostname() {
        assert_eq!(webdav_backup_prefix("darwin", "My Mac"), "darwin_My-Mac");
        assert_eq!(webdav_backup_prefix("win32", "PC-1"), "win32_PC-1");
    }

    #[test]
    fn extracts_timestamp_keys() {
        assert_eq!(
            backup_timestamp_key("darwin_mac_2025-01-02_03-04-05.zip"),
            "2025-01-02_03-04-05"
        );
        assert_eq!(backup_timestamp_key("foo.zip"), "");
        assert_eq!(backup_timestamp_key(""), "");
    }

    #[test]
    fn joins_urls() {
        assert_eq!(
            join_url("https://dav.example.com", "dir"),
            "https://dav.example.com/dir"
        );
        assert_eq!(
            join_url("https://dav.example.com/", "/dir/file.zip"),
            "https://dav.example.com/dir/file.zip"
        );
        assert_eq!(
            join_url("https://dav.example.com/", ""),
            "https://dav.example.com"
        );
    }

    #[test]
    fn decodes_hrefs() {
        assert_eq!(decode_href("a%20b.zip"), "a b.zip");
        assert_eq!(decode_href("a&amp;b"), "a&b");
    }

    #[test]
    fn basenames_from_hrefs() {
        assert_eq!(href_basename("/webdav/dir/a.zip"), "a.zip");
        assert_eq!(href_basename("a.zip"), "a.zip");
        assert_eq!(href_basename("/webdav/dir/"), "dir");
    }

    #[test]
    fn zip_backup_basenames_keeps_only_zips() {
        let hrefs = vec![
            "/webdav/clash-party/".to_string(),
            "/webdav/clash-party/a.zip".to_string(),
            "/webdav/clash-party/notes.txt".to_string(),
            "/webdav/clash-party/subdir".to_string(),
        ];
        assert_eq!(zip_backup_basenames(&hrefs), vec!["a.zip".to_string()]);
    }

    #[test]
    fn zip_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.yaml"), "c: 1\n").unwrap();
        std::fs::create_dir_all(dir.path().join("themes")).unwrap();
        std::fs::write(dir.path().join("themes").join("a.css"), "body{}\n").unwrap();
        std::fs::create_dir_all(dir.path().join("profiles")).unwrap();
        std::fs::write(dir.path().join("profiles").join("p.yaml"), "p: 1\n").unwrap();

        let zip = create_backup_zip(dir.path()).unwrap();
        let out = tempfile::tempdir().unwrap();
        extract_zip(&zip, out.path()).unwrap();

        assert_eq!(
            std::fs::read_to_string(out.path().join("config.yaml")).unwrap(),
            "c: 1\n"
        );
        assert_eq!(
            std::fs::read_to_string(out.path().join("themes").join("a.css")).unwrap(),
            "body{}\n"
        );
        assert_eq!(
            std::fs::read_to_string(out.path().join("profiles").join("p.yaml")).unwrap(),
            "p: 1\n"
        );
    }
}

//! 运行配置生成，语义对照 `src/main/core/factory.ts`（L1 part C）。
//!
//! 顺序与 TS 一致：读 profile → 依次应用 override（yaml 用 deepMerge，js 用 rquickjs
//! 执行 `main(config)`，日志写到 `override/{id}.log`）→ 注入 controled 配置 → 写工作目录
//! 的 `config.yaml`。运行时配置（`runtimeConfig` / `runtimeConfigStr`）保留内存状态，供
//! `getRuntimeConfig` / `getRuntimeConfigStr` 读取。

use std::path::Path;
use std::sync::RwLock;

use serde_json::Value;
use tauri::{AppHandle, Runtime};

use crate::paths::{data_dir, data_dir_join, override_path, rule_path};
use crate::{fsutil, merge, template, yaml};

const SMART_OVERRIDE_ID: &str = "smart-core-override";

/// profile 生成选项，与 TS `GenerateProfileOptions` 一致。
#[derive(Debug, Default, Clone)]
pub struct GenerateProfileOptions {
    pub profile_id: Option<String>,
    pub base_profile: Option<Value>,
    pub age_secret_key: Option<String>,
    pub profile_override_ids: Option<Vec<String>>,
    pub output_path: Option<String>,
    pub update_runtime_config: Option<bool>,
}

/// 内存里的运行时配置（`runtimeConfig` / `runtimeConfigStr`）。
struct RuntimeState {
    config: Value,
    config_str: String,
}

static RUNTIME: RwLock<Option<RuntimeState>> = RwLock::new(None);

/// 对照 JS `parseInt(str)`（十进制、可带 +/-、读到首个非数字停止，无数字返回 NaN）。
fn js_parse_int(s: &str) -> f64 {
    let t = s.trim();
    let (sign, rest) = if let Some(r) = t.strip_prefix('-') {
        (-1.0f64, r)
    } else if let Some(r) = t.strip_prefix('+') {
        (1.0f64, r)
    } else {
        (1.0f64, t)
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    sign * digits.parse::<f64>().unwrap_or(f64::NAN)
}

/// 对照 JS `Number(str)`（含十六进制 `0x` 与 `Infinity`）。无法解析返回 NaN。
fn js_number(s: &str) -> f64 {
    let t = s.trim();
    let lower = t.to_lowercase();
    if lower == "infinity" || lower == "+infinity" {
        return f64::INFINITY;
    }
    if lower == "-infinity" {
        return f64::NEG_INFINITY;
    }
    if (t.starts_with("0x") || t.starts_with("0X")) && t.len() > 2 {
        if t[2..].chars().all(|c| c.is_ascii_hexdigit()) {
            return i64::from_str_radix(&t[2..], 16)
                .map(|v| v as f64)
                .unwrap_or(f64::NAN);
        }
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// 对照 JS `Array.splice(start, 0, item)` 的插入索引（负数从尾部倒数，NaN 归零）。
fn splice_index(pos: f64, len: usize) -> usize {
    if pos.is_nan() {
        return 0;
    }
    if pos < 0.0 {
        (len as f64 + pos).max(0.0) as usize
    } else {
        pos.min(len as f64) as usize
    }
}

/// 处理带偏移量的规则（对照 `processRulesWithOffset`）。
/// 返回 (normal_rules, insert_rules)。规则字符串以 `Value::String` 写入，其余元素保持原类型。
fn process_rules_with_offset(
    rule_strings: &[String],
    current_rules: &[Value],
    is_append: bool,
) -> (Vec<Value>, Vec<Value>) {
    let mut normal_rules: Vec<Value> = Vec::new();
    let mut rules: Vec<Value> = current_rules.to_vec();

    for rule_str in rule_strings {
        let parts: Vec<&str> = rule_str.split(',').collect();
        // 对照 TS `!isNaN(Number(parts[0])) && parts[0].trim() !== '' && parts.length >= 3`。
        let first_is_number = match parts.first() {
            Some(p) if parts.len() >= 3 && !p.trim().is_empty() => !js_number(p).is_nan(),
            _ => false,
        };

        if first_is_number {
            // 对照 TS `parseInt(parts[0])`（与 `Number` 判定分离，如 `1.5`/`0x10`/`5e2`）。
            let offset = js_parse_int(parts[0]);
            let rule = parts[1..].join(",");
            let insert_position = if is_append {
                // 后置规则的插入位置：Math.max(0, rules.length - Math.min(offset, rules.length))
                let inner = offset.min(rules.len() as f64);
                splice_index((rules.len() as f64 - inner).max(0.0), rules.len())
            } else {
                // 前置规则的插入位置：Math.min(offset, rules.length)
                splice_index(offset.min(rules.len() as f64), rules.len())
            };
            rules.insert(insert_position, Value::String(rule));
        } else {
            normal_rules.push(Value::String(rule_str.clone()));
        }
    }

    (normal_rules, rules)
}

/// 判断主机名是否为 IP，返回 4 / 6 / None（对照 `isIP`）。
fn ip_version(host: &str) -> Option<u8> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        Some(4)
    } else if host.parse::<std::net::Ipv6Addr>().is_ok() {
        Some(6)
    } else {
        None
    }
}

/// 关闭 DNS 覆写且最终无启用的 DNS 时清空 dns-hijack；并删除空的 lan-allowed-ips。
/// 对照 TS `profile.tun` truthy 与 `!profile['lan-allowed-ips']?.length` 语义。
fn clean_dns_hijack_and_lan_allowed_ips(profile: &mut Value, control_dns: bool) {
    // 对照 TS `profile.tun` truthy：tun 为 null/false/0 时不清理 dns-hijack。
    if !control_dns
        && profile.get("tun").map(json_truthy).unwrap_or(false)
        && !profile
            .get("dns")
            .and_then(|d| d.get("enable"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        && let Some(tun) = profile.get_mut("tun").and_then(|t| t.as_object_mut())
    {
        tun.insert("dns-hijack".to_string(), Value::Array(Vec::new()));
    }

    // 对照 TS `!profile['lan-allowed-ips']?.length`：
    // 空数组 / null / 无 length 的值（数字/对象/布尔）均删除。
    if profile
        .get("lan-allowed-ips")
        .map(|v| match v {
            Value::Array(a) => a.is_empty(),
            Value::String(s) => s.is_empty(),
            _ => true,
        })
        .unwrap_or(true)
        && let Some(o) = profile.as_object_mut()
    {
        o.remove("lan-allowed-ips");
    }
}

/// Tailscale 的地址段（CGNAT 100.64.0.0/10 + Tailscale 的 IPv6 ULA）。
const TAILSCALE_ROUTE_EXCLUDES: [&str; 2] = ["100.64.0.0/10", "fd7a:115c:a1e0::/48"];

/// TUN 开启时把 Tailscale 地址段排除出 TUN 路由，否则 TUN 拆分出的更细路由（100.64/11 等）
/// 会盖过 Tailscale 自己的 100.64/10，发往 tailnet 机器的包进了 TUN、从物理网卡直连出去，
/// 结果丢包或很慢（远程 SSH 打字卡）。只在生成运行时配置时加，不改用户在设置里填的列表。
fn ensure_tailscale_tun_exclude(profile: &mut Value) {
    let Some(tun) = profile.get_mut("tun").and_then(|t| t.as_object_mut()) else {
        return;
    };
    if tun.get("enable").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    let list = tun
        .entry("route-exclude-address")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !list.is_array() {
        *list = Value::Array(Vec::new());
    }
    let Some(arr) = list.as_array_mut() else {
        return;
    };
    for cidr in TAILSCALE_ROUTE_EXCLUDES {
        let present = arr
            .iter()
            .filter_map(|v| v.as_str())
            .any(|s| s.trim().eq_ignore_ascii_case(cidr));
        if !present {
            arr.push(Value::String(cidr.to_string()));
        }
    }
}

/// Tailscale 用的域名后缀。内核自己的 DNS（DoH doh.pub / alidns）查 `*.ts.net` 会拿到
/// NXDOMAIN（公网没有这条记录，只有 MagicDNS 100.100.100.100 知道），于是按域名访问
/// Tailscale 上的服务会解析失败、请求被丢到「漏网之鱼」走代理，结果打不开。
const TAILSCALE_DOMAIN_SUFFIXES: [&str; 2] = ["ts.net", "tailscale.com"];

/// 让 `*.ts.net` 直连并用系统 DNS 解析：
/// 1. DNS 的 `nameserver-policy` 把这两个后缀交给 `system`（macOS 的系统解析会问 MagicDNS）；
/// 2. 规则表最前面加 `DOMAIN-SUFFIX,ts.net,🎯 全球直连,no-resolve`，
///    域名规则匹配在解析之前，所以一定会走直连、不依赖内核能不能解析。
fn ensure_tailscale_dns_routing(profile: &mut Value) {
    // DNS：nameserver-policy（关掉 DNS 覆写时整块 dns 已被移除，跳过）
    if let Some(dns) = profile.get_mut("dns").and_then(|d| d.as_object_mut()) {
        let policy = dns
            .entry("nameserver-policy")
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !policy.is_object() {
            *policy = Value::Object(serde_json::Map::new());
        }
        if let Some(map) = policy.as_object_mut() {
            for suffix in TAILSCALE_DOMAIN_SUFFIXES {
                let key = format!("+.{suffix}");
                let present = map.keys().any(|k| k.eq_ignore_ascii_case(&key));
                if !present {
                    map.insert(key, Value::String("system".into()));
                }
            }
        }
    }

    // 规则：放进最前面，no-resolve 表示只看域名、不做解析
    let Some(rules) = profile.get_mut("rules").and_then(|r| r.as_array_mut()) else {
        return;
    };
    let mut prefix: Vec<Value> = Vec::new();
    for suffix in TAILSCALE_DOMAIN_SUFFIXES {
        let rule = format!("DOMAIN-SUFFIX,{suffix},🎯 全球直连,no-resolve");
        let exists = rules.iter().any(|r| r.as_str() == Some(rule.as_str()));
        if !exists {
            prefix.push(Value::String(rule));
        }
    }
    if !prefix.is_empty() {
        prefix.append(rules);
        *rules = prefix;
    }
}

/// 智能覆写启用且 TUN 开启时，把代理服务器 IP 加入 route-exclude-address。
/// 返回本次新增的 CIDR 列表（对照 `ensureSmartProxyServerTunExclude`）。
fn ensure_smart_proxy_server_tun_exclude(profile: &mut Value, enabled: bool) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    let tun_enabled = profile
        .get("tun")
        .and_then(|t| t.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !tun_enabled {
        return Vec::new();
    }
    let Some(proxies) = profile.get("proxies").and_then(|p| p.as_array()).cloned() else {
        return Vec::new();
    };

    // 保证 route-exclude-address 存在且为数组
    let Some(tun_obj) = profile.get_mut("tun").and_then(|t| t.as_object_mut()) else {
        return Vec::new();
    };
    if !tun_obj
        .get("route-exclude-address")
        .map(|v| v.is_array())
        .unwrap_or(false)
    {
        tun_obj.insert(
            "route-exclude-address".to_string(),
            Value::Array(Vec::new()),
        );
    }
    let Some(route_exclude) = tun_obj
        .get_mut("route-exclude-address")
        .and_then(|v| v.as_array_mut())
    else {
        return Vec::new();
    };

    let mut existing: std::collections::HashSet<String> = route_exclude
        .iter()
        .filter_map(|v| v.as_str())
        .map(|s| s.trim().to_lowercase())
        .collect();
    let mut added: Vec<String> = Vec::new();

    for proxy in &proxies {
        if !proxy.is_object() {
            continue;
        }
        let host = match proxy.get("server") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => continue,
        };
        let host_lower = host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_lowercase();
        let ipv = match ip_version(&host_lower) {
            Some(v) => v,
            None => continue,
        };
        let cidr = if ipv == 4 {
            format!("{host_lower}/32")
        } else {
            format!("{host_lower}/128")
        };
        if existing.contains(&host_lower) || existing.contains(&cidr) {
            continue;
        }
        route_exclude.push(Value::String(cidr.clone()));
        existing.insert(cidr.clone());
        added.push(cidr);
    }

    added
}

/// 解密 age 内容；非 armored 原样返回（对照 `decryptAgeContent`）。
fn decrypt_age_content(content: &str, secret_key: &str, label: &str) -> Result<String, String> {
    crate::age::decrypt_age_content(content, secret_key, label)
}

/// 读 override 文件内容（不存在返回 ""，对照 `getOverride`）。
fn read_override_file(data_dir: &Path, id: &str, ext: &str) -> Result<String, String> {
    let path = override_path(data_dir, id, ext)?;
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// 写 override 日志（对照 `runOverrideScript` 里的 `log`）。
fn write_override_log(data_dir: &Path, id: &str, level: &str, data: &str, truncate: bool) {
    let Ok(path) = override_path(data_dir, id, "log") else {
        return;
    };
    let line = format!("[{level}] {data}\n");
    let res = if truncate {
        std::fs::write(&path, line.as_bytes())
    } else {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(line.as_bytes()))
    };
    let _ = res;
}

const JS_MEMORY_LIMIT: usize = 256 * 1024 * 1024;
const JS_STACK_LIMIT: usize = 4 * 1024 * 1024;
const JS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// 执行 JS override 脚本（对照 `runOverrideScript`）。
/// 非对象返回或执行失败 → 保留原 profile 并写 exception 日志。
fn run_override_script(data_dir: &Path, profile: Value, script: &str, override_id: &str) -> Value {
    // rquickjs runtime 创建失败极罕见；失败时按 TS 的 catch 语义保留原 profile。
    let (_runtime, context) =
        match (|| -> Result<(rquickjs::Runtime, rquickjs::Context), String> {
            let rt = rquickjs::Runtime::new().map_err(|e| e.to_string())?;
            // 用户脚本不受信任：限制内存和栈，并在超时后中断，避免死循环卡住内核启动
            rt.set_memory_limit(JS_MEMORY_LIMIT);
            rt.set_max_stack_size(JS_STACK_LIMIT);
            let deadline = std::time::Instant::now() + JS_TIMEOUT;
            rt.set_interrupt_handler(Some(Box::new(move || std::time::Instant::now() > deadline)));
            let ctx = rquickjs::Context::full(&rt).map_err(|e| e.to_string())?;
            Ok((rt, ctx))
        })() {
            Ok(x) => x,
            Err(e) => {
                write_override_log(
                    data_dir,
                    override_id,
                    "exception",
                    &format!("脚本执行失败：{e}"),
                    false,
                );
                return profile;
            }
        };

    let data_dir_buf = data_dir.to_path_buf();
    let override_id_owned = override_id.to_string();
    let profile_json = serde_json::to_string(&profile).unwrap_or_else(|_| "{}".to_string());
    let code = format!("{script} main({profile_json})");

    let result: Value = context.with(|ctx| {
        // console.log/info/error/debug 映射为日志写入（与 TS 相同的 `[type] ${JSON.stringify(data)}`）。
        let console_obj = match rquickjs::Object::new(ctx.clone()) {
            Ok(o) => o,
            Err(_) => {
                write_override_log(
                    &data_dir_buf,
                    &override_id_owned,
                    "exception",
                    "脚本执行失败：分配 console 失败",
                    false,
                );
                return profile.clone();
            }
        };
        for level in ["log", "info", "error", "debug"] {
            let ctx = ctx.clone();
            let data_dir = data_dir_buf.clone();
            let override_id = override_id_owned.clone();
            // 用闭包只接收一个 `Value`（ctx 从 value 上取，lifetime 一致），避免 Ctx 捕获。
            let f = match rquickjs::Function::new(ctx.clone(), move |data: rquickjs::Value| {
                let ctx = data.ctx().clone();
                // 对照 TS `JSON.stringify(data)`：undefined 返回 `undefined` 而非 `null`。
                let json = match ctx.json_stringify(data) {
                    Ok(Some(s)) => s.to_string().unwrap_or_else(|_| "null".to_string()),
                    Ok(None) => "undefined".to_string(),
                    Err(_) => "null".to_string(),
                };
                write_override_log(&data_dir, &override_id, level, &json, false);
            }) {
                Ok(f) => f,
                Err(_) => continue,
            };
            let _ = console_obj.set(level, f);
        }
        if ctx.globals().set("console", console_obj).is_err() {
            write_override_log(
                &data_dir_buf,
                &override_id_owned,
                "exception",
                "脚本执行失败：设置 console 失败",
                false,
            );
            return profile.clone();
        }

        write_override_log(
            &data_dir_buf,
            &override_id_owned,
            "info",
            "开始执行脚本",
            true,
        );

        match ctx.eval::<rquickjs::Value, _>(code) {
            Err(e) => {
                write_override_log(
                    &data_dir_buf,
                    &override_id_owned,
                    "exception",
                    &format!("脚本执行失败：{e}"),
                    false,
                );
                profile.clone()
            }
            Ok(v) => {
                // 返回非对象视作失败，保留原 profile（对照 typeof !== 'object'）。
                if !matches!(v.type_of(), rquickjs::Type::Object | rquickjs::Type::Array) {
                    write_override_log(
                        &data_dir_buf,
                        &override_id_owned,
                        "exception",
                        "脚本执行失败：脚本返回值必须是对象",
                        false,
                    );
                    profile.clone()
                } else {
                    match ctx.json_stringify(v) {
                        Ok(Some(json)) => {
                            let json_str = json.to_string().unwrap_or_else(|_| String::new());
                            match serde_json::from_str::<Value>(&json_str) {
                                Ok(o) if o.is_object() => o,
                                _ => {
                                    write_override_log(
                                        &data_dir_buf,
                                        &override_id_owned,
                                        "exception",
                                        "脚本执行失败：脚本返回值必须是对象",
                                        false,
                                    );
                                    profile.clone()
                                }
                            }
                        }
                        _ => {
                            write_override_log(
                                &data_dir_buf,
                                &override_id_owned,
                                "exception",
                                "脚本执行失败：脚本返回值必须是对象",
                                false,
                            );
                            profile.clone()
                        }
                    }
                }
            }
        }
    });

    if result != profile {
        write_override_log(data_dir, override_id, "info", "脚本执行成功", false);
    }
    result
}

/// 从 override 配置项里挑出 global 项（对照 TS `items.filter((item) => item.global)`，任意 truthy）。
fn global_override_ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter(|i| json_truthy(i.get("global").unwrap_or(&Value::Null)))
        .filter_map(|i| i.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .collect()
}

/// 把 profile 的 `override` 字段（数组/字符串/其它）转成 id 列表。
/// 对照 TS `?.override ?? []`：非数组（如字符串）会 concat 成单个元素。
fn coerce_profile_override_ids(override_field: Option<&Value>) -> Vec<String> {
    match override_field {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// `getOrderedOverrideIds`：返回 (normal, smart)。
async fn get_ordered_override_ids<R: Runtime>(
    app: &AppHandle<R>,
    current: Option<&str>,
    profile_override_ids: Option<&[String]>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let override_config = crate::config::overrides::get_override_config_impl(app, false).await?;
    let items = override_config
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let global_override = global_override_ids(&items);

    let profile_override: Vec<String> = match profile_override_ids {
        Some(ids) => ids.to_vec(),
        None => {
            let item =
                crate::config::profile::get_profile_item_impl(app, current.map(|s| s.to_string()))
                    .await?;
            coerce_profile_override_ids(item.get("override"))
        }
    };

    // 去重（保持 global 在前，profile 在后的顺序）
    let mut seen = std::collections::HashSet::new();
    let mut ordered: Vec<String> = Vec::new();
    for id in global_override.into_iter().chain(profile_override) {
        if seen.insert(id.clone()) {
            ordered.push(id);
        }
    }

    let normal = ordered
        .iter()
        .filter(|id| id.as_str() != SMART_OVERRIDE_ID)
        .cloned()
        .collect();
    let smart = ordered
        .iter()
        .filter(|id| id.as_str() == SMART_OVERRIDE_ID)
        .cloned()
        .collect();
    Ok((normal, smart))
}

/// `applyOverrides`：依次应用 override。
async fn apply_overrides<R: Runtime>(
    app: &AppHandle<R>,
    data_dir: &Path,
    mut profile: Value,
    override_ids: &[String],
    age_secret_key: &str,
) -> Result<Value, String> {
    for ov in override_ids {
        let item = crate::config::overrides::get_override_item_impl(app, ov.clone()).await?;
        // 对照 TS `item?.ext`：读文件用 `item?.ext || 'js'`，但 switch 用原始值——
        // undefined / 未知 ext 不执行任何覆写（switch 无匹配分支）。
        let raw_ext = item
            .as_ref()
            .and_then(|i| i.get("ext"))
            .and_then(|v| v.as_str());
        // 读文件用 `item?.ext || 'js'`（空串也是 falsy，回退 js）。
        let read_ext = raw_ext.filter(|e| !e.is_empty()).unwrap_or("js");
        let content = read_override_file(data_dir, ov, read_ext)?;
        match raw_ext {
            Some("js") => {
                // QuickJS 是同步执行的，放到阻塞线程池，避免占住 tokio worker
                let dir = data_dir.to_path_buf();
                let id = ov.clone();
                let script = content.clone();
                let input = profile.clone();
                profile = tokio::task::spawn_blocking(move || {
                    run_override_script(&dir, input, &script, &id)
                })
                .await
                .unwrap_or(profile);
            }
            Some("yaml") => {
                let decrypted =
                    decrypt_age_content(&content, age_secret_key, &format!("override \"{ov}\""))?;
                let mut patch = yaml::parse(&decrypted);
                if !patch.is_object() {
                    patch = Value::Object(Default::default());
                }
                merge::deep_merge(&mut profile, &patch, true);
            }
            _ => {}
        }
    }
    Ok(profile)
}

/// `applyRuleOverride`：应用 rules/{id}.yaml。
async fn apply_rule_override(data_dir: &Path, current: Option<&str>, mut profile: Value) -> Value {
    // 对照 TS `rulePath(current || 'default')`：空串视为缺失，回退 "default"。
    let rule_file = match rule_path(
        data_dir,
        current.filter(|c| !c.is_empty()).unwrap_or("default"),
    ) {
        Ok(p) => p,
        Err(_) => return profile,
    };
    if !rule_file.exists() {
        return profile;
    }
    let content = match std::fs::read_to_string(&rule_file) {
        Ok(c) => c,
        Err(_) => return profile,
    };
    let rule_data = yaml::parse(&content);
    let Some(rule_obj) = rule_data.as_object() else {
        return profile;
    };

    if !profile.get("rules").map(|v| v.is_array()).unwrap_or(false) {
        profile["rules"] = Value::Array(Vec::new());
    }
    // 浅拷贝，保留原始规则元素类型（字符串/数组/其它），对照 TS `[...profile.rules]`。
    let mut rules: Vec<Value> = profile
        .get("rules")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if let Some(prepend) = rule_obj.get("prepend").and_then(|v| v.as_array())
        && !prepend.is_empty()
    {
        let prepend_strs: Vec<String> = prepend
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        let (normal, inserted) = process_rules_with_offset(&prepend_strs, &rules, false);
        rules = normal.into_iter().chain(inserted.into_iter()).collect();
    }

    if let Some(append) = rule_obj.get("append").and_then(|v| v.as_array())
        && !append.is_empty()
    {
        let append_strs: Vec<String> = append
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        let (normal, inserted) = process_rules_with_offset(&append_strs, &rules, true);
        rules = inserted.into_iter().chain(normal.into_iter()).collect();
    }

    if let Some(delete) = rule_obj.get("delete").and_then(|v| v.as_array())
        && !delete.is_empty()
    {
        let delete_set: std::collections::HashSet<String> = delete
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        // 对照 TS：数组规则 join(',') 后再比较，其余类型不匹配字符串 delete 条目。
        rules.retain(|r| {
            let key = match r {
                Value::Array(a) => a
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
                    .join(","),
                Value::String(s) => s.clone(),
                _ => return true,
            };
            !delete_set.contains(&key)
        });
    }

    profile["rules"] = Value::Array(rules);
    profile
}

/// `prepareProfileWorkDir`：复制地理数据文件到 profile 工作目录。
async fn prepare_profile_work_dir(data_dir: &Path, current: Option<&str>) {
    let work_dir = data_dir_join(data_dir, "work");
    let profile_work_dir = work_dir.join(current.unwrap_or("default"));
    let _ = std::fs::create_dir_all(&profile_work_dir);

    let files = [
        "country.mmdb",
        "geoip.metadb",
        "geoip.dat",
        "geosite.dat",
        "ASN.mmdb",
        "BundleMRS.7z",
        "Model.bin",
    ];
    for file in files {
        let source = work_dir.join(file);
        let target = profile_work_dir.join(file);
        if !source.exists() {
            continue;
        }
        let should_copy = !target.exists() || is_source_newer(&source, &target);
        if should_copy {
            let _ = std::fs::copy(&source, &target);
        }
    }
}

fn is_source_newer(source: &Path, target: &Path) -> bool {
    match (std::fs::metadata(source), std::fs::metadata(target)) {
        (Ok(s), Ok(t)) => match (s.modified(), t.modified()) {
            (Ok(sm), Ok(tm)) => sm > tm,
            _ => true,
        },
        _ => true,
    }
}

/// `getProfile` + `parseProfileContent`：读 profile 文件、age 解密、HTML 检测、解析。
/// 文件不存在时返回默认空 profile（对照 TS `getProfileStr` 的 defaultProfile 回退）。
fn read_profile(filename: &Path, age_secret_key: &str, label: &str) -> Result<Value, String> {
    if !filename.exists() {
        return Ok(empty_profile());
    }
    let content =
        std::fs::read_to_string(filename).map_err(|e| format!("{}: {e}", filename.display()))?;
    parse_profile_content(&content, age_secret_key, label)
}

/// 默认空 profile（对照 `src/main/utils/template.ts` 的 `defaultProfile`）。
fn empty_profile() -> Value {
    serde_json::json!({
        "proxies": [],
        "proxy-groups": [],
        "rules": []
    })
}

/// 对照 JS 的 truthiness：null/undefined/false/0/"" 为假，其余为真（含任意非零数字与字符串）。
fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub(crate) fn parse_profile_content(
    content: &str,
    age_secret_key: &str,
    label: &str,
) -> Result<Value, String> {
    let profile = decrypt_age_content(content, age_secret_key, &format!("profile \"{label}\""))?;
    let trimmed = profile.trim();
    if trimmed.starts_with("<!DOCTYPE")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<HTML")
        || has_style_tag(trimmed)
    {
        return Err(format!(
            "Profile \"{label}\" contains HTML instead of YAML. The subscription may have returned an error page. Please re-import or update the subscription."
        ));
    }
    // 对照 TS `parseProfileContent`：解析失败抛出 `Failed to parse profile "...": ...`。
    let result = match yaml::parse_raw_result(&profile) {
        Ok(v) => v,
        Err(e) => return Err(format!("Failed to parse profile \"{label}\": {e}")),
    };
    if !result.is_object() {
        Ok(Value::Object(Default::default()))
    } else {
        Ok(result)
    }
}

fn has_style_tag(trimmed: &str) -> bool {
    // 对照 /<style[^>]*>/i，只在前 500 字符内查找。
    // `<style` 后跟任意非 `>` 字符再跟 `>`，等价于 `<style` 之后存在一个 `>`。
    let head: String = trimmed.chars().take(500).collect();
    let lower = head.to_lowercase();
    match lower.find("<style") {
        Some(idx) => lower[idx + "<style".len()..].find('>').is_some(),
        None => false,
    }
}

/// `generateProfile` 核心逻辑，供 tauri 命令 / rust-bridge / 内部调用共用。
pub async fn generate_profile_impl<R: Runtime>(
    app: &AppHandle<R>,
    pending_controled_mihomo_config: Option<Value>,
    options: GenerateProfileOptions,
) -> Result<Option<String>, String> {
    let dir = data_dir(app)?;

    let profile_config = crate::config::profile::get_profile_config_impl(app, true).await?;
    let current = profile_config
        .get("current")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let profile_id = options.profile_id.clone().or_else(|| current.clone());

    let current_profile_item =
        crate::config::profile::get_profile_item_impl(app, profile_id.clone()).await?;
    // baseProfile：options.baseProfile ?? getProfile(profileId)
    // `null` 是 nullish，TS 会回退到 getProfile（对照 `options.baseProfile ?? getProfile(...)`）。
    let base_profile = match options.base_profile.clone().filter(|b| !b.is_null()) {
        Some(b) => b,
        None => {
            let id = profile_id.clone().unwrap_or_else(|| "default".to_string());
            let filename = crate::paths::profile_path(&dir, &id)?;
            let secret = current_profile_item
                .get("ageSecretKey")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            read_profile(&filename, &secret, &id)?
        }
    };

    let (normal_ids, smart_ids) = get_ordered_override_ids(
        app,
        profile_id.as_deref(),
        options.profile_override_ids.as_deref(),
    )
    .await?;

    let fetched_controled =
        crate::config::mihomo::get_controled_mihomo_config_impl(app, false).await?;
    let controled = pending_controled_mihomo_config.unwrap_or(fetched_controled);

    let age_secret_key = options
        .age_secret_key
        .clone()
        .or_else(|| {
            current_profile_item
                .get("ageSecretKey")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();

    let profile_with_normal =
        apply_overrides(app, &dir, base_profile, &normal_ids, &age_secret_key).await?;
    let profile_with_rule =
        apply_rule_override(&dir, profile_id.as_deref(), profile_with_normal).await;
    let current_profile =
        apply_overrides(app, &dir, profile_with_rule, &smart_ids, &age_secret_key).await?;

    let app_config = crate::config::app::get_app_config_impl(app, false).await?;
    let control_dns = app_config
        .get("controlDns")
        .and_then(|v| v.as_bool())
        .unwrap_or(template::DEFAULT_CONTROL_DNS);
    let control_sniff = app_config
        .get("controlSniff")
        .and_then(|v| v.as_bool())
        .unwrap_or(template::DEFAULT_CONTROL_SNIFF);
    let use_nameserver_policy = app_config
        .get("useNameserverPolicy")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut controled = controled;
    if !control_dns && let Some(o) = controled.as_object_mut() {
        o.remove("dns");
        o.remove("hosts");
    }
    if !control_sniff && let Some(o) = controled.as_object_mut() {
        o.remove("sniffer");
    }
    if !use_nameserver_policy
        && controled
            .get("dns")
            .and_then(|d| d.get("nameserver-policy"))
            .is_some()
        && let Some(o) = controled["dns"].as_object_mut()
    {
        o.remove("nameserver-policy");
    }

    let mut profile = current_profile;
    merge::deep_merge(&mut profile, &controled, false);

    // 关闭 DNS 覆写时若最终无启用的 DNS 且 tun 开启，清空 dns-hijack；
    // 并删除空的 lan-allowed-ips（对照 TS 的 truthiness / `?.length` 语义）。
    clean_dns_hijack_and_lan_allowed_ips(&mut profile, control_dns);

    ensure_tailscale_tun_exclude(&mut profile);
    ensure_tailscale_dns_routing(&mut profile);

    let added = ensure_smart_proxy_server_tun_exclude(&mut profile, !smart_ids.is_empty());
    if !added.is_empty() {
        log::info!("Added Smart Override proxy server TUN route excludes {added:?}");
    }

    if profile.get("external-controller").and_then(|v| v.as_str()) == Some("") {
        let keys = [
            "external-controller",
            "external-ui",
            "external-ui-url",
            "external-controller-cors",
        ];
        for k in keys {
            if let Some(o) = profile.as_object_mut() {
                o.remove(k);
            }
        }
    } else if profile.get("external-ui").and_then(|v| v.as_str()) == Some("") {
        for k in ["external-ui", "external-ui-url"] {
            if let Some(o) = profile.as_object_mut() {
                o.remove(k);
            }
        }
    }

    let next_runtime_config_str = yaml::stringify(&profile);

    let mut core_profile = profile.clone();
    let log_level = core_profile
        .get("log-level")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !matches!(log_level, "info" | "debug") {
        core_profile["log-level"] = Value::String("info".to_string());
    }
    let core_config_str = yaml::stringify(&core_profile);

    let diff_work_dir = app_config
        .get("diffWorkDir")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if diff_work_dir && options.output_path.is_none() {
        prepare_profile_work_dir(&dir, profile_id.as_deref()).await;
    }

    let output_path: std::path::PathBuf = options
        .output_path
        .clone()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let work = data_dir_join(&dir, "work");
            if diff_work_dir {
                work.join(profile_id.as_deref().unwrap_or("default"))
                    .join("config.yaml")
            } else {
                work.join("config.yaml")
            }
        });
    fsutil::atomic_write(&output_path, core_config_str.as_bytes())?;

    if options.update_runtime_config.unwrap_or(true) {
        let mut guard = RUNTIME.write().unwrap_or_else(|e| e.into_inner());
        *guard = Some(RuntimeState {
            config: profile,
            config_str: next_runtime_config_str,
        });
    }

    Ok(profile_id)
}

/// `getRuntimeConfig`：返回内存里的运行时配置。
pub fn get_runtime_config() -> Value {
    let guard = RUNTIME.read().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .map(|s| s.config.clone())
        .unwrap_or(Value::Object(Default::default()))
}

/// `getRuntimeConfigStr`：返回内存里的运行时配置 YAML 字符串。
pub fn get_runtime_config_str() -> String {
    let guard = RUNTIME.read().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .map(|s| s.config_str.clone())
        .unwrap_or_default()
}

/// `generateProfile` channel。
#[tauri::command]
pub async fn generate_profile<R: Runtime>(
    app: AppHandle<R>,
    pending: Option<Value>,
    options: Option<Value>,
) -> Result<Option<String>, String> {
    let opts = parse_options(options.unwrap_or(Value::Null));
    generate_profile_impl(&app, pending, opts).await
}

/// `getRuntimeConfig` channel。
#[tauri::command]
pub async fn get_runtime_config_cmd() -> Value {
    get_runtime_config()
}

/// `getRuntimeConfigStr` channel。
#[tauri::command]
pub async fn get_runtime_config_str_cmd() -> String {
    get_runtime_config_str()
}

/// 从 JSON 解析 `GenerateProfileOptions`（camelCase）。
pub fn parse_options(value: Value) -> GenerateProfileOptions {
    let obj = value.as_object();
    let get = |k: &str| obj.and_then(|o| o.get(k)).cloned();
    GenerateProfileOptions {
        profile_id: get("profileId").and_then(|v| v.as_str().map(|s| s.to_string())),
        // 对照 TS `options.baseProfile ?? getProfile(...)`：null 是 nullish，视为缺失。
        base_profile: get("baseProfile").filter(|v| !v.is_null()),
        age_secret_key: get("ageSecretKey").and_then(|v| v.as_str().map(|s| s.to_string())),
        profile_override_ids: get("profileOverrideIds").and_then(|v| {
            v.as_array().map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
        }),
        output_path: get("outputPath").and_then(|v| v.as_str().map(|s| s.to_string())),
        update_runtime_config: get("updateRuntimeConfig").and_then(|v| v.as_bool()),
    }
}

#[cfg(test)]
mod js_override_tests {
    use super::*;
    use serde_json::json;

    fn run(script: &str) -> Value {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("override")).unwrap();
        run_override_script(dir.path(), json!({"mode": "rule"}), script, "t")
    }

    #[test]
    fn applies_main_result() {
        let out = run("function main(c) { c.mode = 'global'; return c }");
        assert_eq!(out["mode"], "global");
    }

    #[test]
    fn keeps_profile_when_script_throws_or_returns_non_object() {
        assert_eq!(
            run("function main(c) { throw new Error('x') }")["mode"],
            "rule"
        );
        assert_eq!(run("function main(c) { return 1 }")["mode"], "rule");
    }

    #[test]
    fn interrupts_infinite_loop() {
        let start = std::time::Instant::now();
        let out = run("function main(c) { while (true) {} }");
        assert_eq!(out["mode"], "rule");
        assert!(start.elapsed() < JS_TIMEOUT + std::time::Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offset_rules_prepend_insert_at_offset() {
        // 前置：2,DOMAIN-SUFFIX,example.com 插入到索引 2（min(2, len)）
        let (normal, inserted) = process_rules_with_offset(
            &["2,DOMAIN-SUFFIX,example.com".to_string()],
            &[json!("R1"), json!("R2"), json!("R3")],
            false,
        );
        assert!(normal.is_empty());
        assert_eq!(
            inserted,
            vec![
                json!("R1"),
                json!("R2"),
                json!("DOMAIN-SUFFIX,example.com"),
                json!("R3")
            ]
        );
    }

    #[test]
    fn offset_rules_append_insert_at_end_offset() {
        // 后置：1,DOMAIN-SUFFIX,example.com 插入到 len - min(1, len) = 2
        let (normal, inserted) = process_rules_with_offset(
            &["1,DOMAIN-SUFFIX,example.com".to_string()],
            &[json!("R1"), json!("R2"), json!("R3")],
            true,
        );
        assert!(normal.is_empty());
        assert_eq!(
            inserted,
            vec![
                json!("R1"),
                json!("R2"),
                json!("DOMAIN-SUFFIX,example.com"),
                json!("R3")
            ]
        );
    }

    #[test]
    fn offset_rules_mix_normal_and_offset() {
        let (normal, inserted) = process_rules_with_offset(
            &["0,DOMAIN-SUFFIX,a.com".to_string(), "PLAIN".to_string()],
            &[json!("R1")],
            false,
        );
        assert_eq!(normal, vec![json!("PLAIN")]);
        assert_eq!(inserted, vec![json!("DOMAIN-SUFFIX,a.com"), json!("R1")]);
    }

    #[test]
    fn offset_rules_uses_parse_int_semantics() {
        // 对照 TS：`1.5` 被判为数字，偏移取 parseInt("1.5") = 1；`0x10` -> 0。
        let (normal, inserted) = process_rules_with_offset(
            &["1.5,DOMAIN-SUFFIX,a.com".to_string()],
            &[json!("R1"), json!("R2")],
            false,
        );
        assert!(normal.is_empty());
        assert_eq!(
            inserted,
            vec![json!("R1"), json!("DOMAIN-SUFFIX,a.com"), json!("R2")]
        );

        let (normal, inserted) = process_rules_with_offset(
            &["0x10,MATCH,DIRECT".to_string()],
            &[json!("R1"), json!("R2")],
            false,
        );
        assert!(normal.is_empty());
        assert_eq!(
            inserted,
            vec![json!("MATCH,DIRECT"), json!("R1"), json!("R2")]
        );
    }

    #[test]
    fn offset_rules_negative_index_splice() {
        // 对照 TS `splice(-1, 0, rule)`：负数从尾部倒数，-1 插入到最后元素之前。
        let (normal, inserted) = process_rules_with_offset(
            &["-1,DOMAIN-SUFFIX,x".to_string()],
            &[json!("R1"), json!("R2")],
            false,
        );
        assert!(normal.is_empty());
        assert_eq!(
            inserted,
            vec![json!("R1"), json!("DOMAIN-SUFFIX,x"), json!("R2")]
        );
    }

    #[test]
    fn ip_version_detects_v4_v6_and_hostnames() {
        assert_eq!(ip_version("1.2.3.4"), Some(4));
        assert_eq!(ip_version("[1.2.3.4]"), Some(4));
        assert_eq!(ip_version("::1"), Some(6));
        assert_eq!(ip_version("[::1]"), Some(6));
        assert_eq!(ip_version("example.com"), None);
    }

    #[test]
    fn tailscale_domains_go_direct_with_system_dns() {
        let mut profile = json!({
            "dns": {"nameserver-policy": {"+.google.com": "https://8.8.8.8/dns-query"}},
            "rules": ["DOMAIN-SUFFIX,acl4.ssr,🎯 全球直连", "IP-CIDR,100.64.0.0/10,🎯 全球直连,no-resolve"]
        });
        ensure_tailscale_dns_routing(&mut profile);
        let policy = profile["dns"]["nameserver-policy"].as_object().unwrap();
        assert_eq!(
            policy.get("+.ts.net").and_then(|v| v.as_str()),
            Some("system")
        );
        assert_eq!(
            policy.get("+.tailscale.com").and_then(|v| v.as_str()),
            Some("system")
        );
        // 用户自己的策略不丢
        assert_eq!(
            policy.get("+.google.com").and_then(|v| v.as_str()),
            Some("https://8.8.8.8/dns-query")
        );
        let rules: Vec<_> = profile["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r.as_str())
            .collect();
        assert_eq!(rules[0], "DOMAIN-SUFFIX,ts.net,🎯 全球直连,no-resolve");
        assert_eq!(
            rules[1],
            "DOMAIN-SUFFIX,tailscale.com,🎯 全球直连,no-resolve"
        );
        assert!(rules.contains(&"DOMAIN-SUFFIX,acl4.ssr,🎯 全球直连"));
        // 重复调用不会重复插入
        ensure_tailscale_dns_routing(&mut profile);
        assert_eq!(profile["rules"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn tailscale_dns_routing_tolerates_missing_dns_block() {
        // 关掉 DNS 覆写时没有 dns 块：只补规则，不报错
        let mut profile = json!({"rules": []});
        ensure_tailscale_dns_routing(&mut profile);
        assert_eq!(
            profile["rules"].as_array().unwrap().len(),
            2,
            "规则仍要插入"
        );
        assert!(profile.get("dns").is_none(), "不能凭空造出 dns 块");
    }

    #[test]
    fn tailscale_ranges_excluded_only_when_tun_on() {
        let mut on = json!({"tun": {"enable": true, "route-exclude-address": ["100.100.6.0/16"]}});
        ensure_tailscale_tun_exclude(&mut on);
        assert_eq!(
            on["tun"]["route-exclude-address"],
            json!(["100.100.6.0/16", "100.64.0.0/10", "fd7a:115c:a1e0::/48"])
        );
        // 重复调用不会重复添加
        ensure_tailscale_tun_exclude(&mut on);
        assert_eq!(
            on["tun"]["route-exclude-address"]
                .as_array()
                .map(|a| a.len()),
            Some(3)
        );
        // 没有列表时补上
        let mut bare = json!({"tun": {"enable": true}});
        ensure_tailscale_tun_exclude(&mut bare);
        assert_eq!(
            bare["tun"]["route-exclude-address"],
            json!(["100.64.0.0/10", "fd7a:115c:a1e0::/48"])
        );
        // TUN 关闭时不动
        let mut off = json!({"tun": {"enable": false, "route-exclude-address": []}});
        ensure_tailscale_tun_exclude(&mut off);
        assert_eq!(off["tun"]["route-exclude-address"], json!([]));
    }

    #[test]
    fn smart_tun_exclude_adds_cidrs() {
        let mut profile = json!({
            "tun": {"enable": true, "route-exclude-address": []},
            "proxies": [
                {"name": "a", "server": "1.2.3.4"},
                {"name": "b", "server": "1.2.3.4"},
                {"name": "c", "server": "::1"},
                {"name": "d", "server": "example.com"}
            ]
        });
        let added = ensure_smart_proxy_server_tun_exclude(&mut profile, true);
        assert_eq!(added, vec!["1.2.3.4/32".to_string(), "::1/128".to_string()]);
        assert_eq!(
            profile["tun"]["route-exclude-address"],
            json!(["1.2.3.4/32", "::1/128"])
        );
    }

    #[test]
    fn smart_tun_exclude_skips_when_disabled_or_no_tun() {
        let mut p1 = json!({"tun": {"enable": true, "route-exclude-address": []}, "proxies": [{"server": "1.2.3.4"}]});
        assert!(ensure_smart_proxy_server_tun_exclude(&mut p1, false).is_empty());

        let mut p2 = json!({"tun": {"enable": false, "route-exclude-address": []}, "proxies": [{"server": "1.2.3.4"}]});
        assert!(ensure_smart_proxy_server_tun_exclude(&mut p2, true).is_empty());
    }

    #[test]
    fn decrypt_age_content_via_age_module() {
        // 非 armored 原样返回
        assert_eq!(
            decrypt_age_content("proxies: []", "", "x").unwrap(),
            "proxies: []"
        );
    }

    #[test]
    fn parse_options_maps_camel_case() {
        let opts = parse_options(json!({
            "profileId": "abc",
            "ageSecretKey": "k",
            "profileOverrideIds": ["x", "y"],
            "outputPath": "/tmp/x",
            "updateRuntimeConfig": false
        }));
        assert_eq!(opts.profile_id.as_deref(), Some("abc"));
        assert_eq!(opts.age_secret_key.as_deref(), Some("k"));
        assert_eq!(
            opts.profile_override_ids.as_deref(),
            Some(&["x".to_string(), "y".to_string()][..])
        );
        assert_eq!(opts.output_path.as_deref(), Some("/tmp/x"));
        assert_eq!(opts.update_runtime_config, Some(false));
    }

    #[test]
    fn parse_profile_rejects_html() {
        let err = parse_profile_content("<!DOCTYPE html><body></body>", "", "abc").unwrap_err();
        assert!(err.contains("HTML"), "{err}");
        let err2 = parse_profile_content("<html></html>", "", "abc").unwrap_err();
        assert!(err2.contains("HTML"), "{err2}");
        let err3 = parse_profile_content("  <HTML><body></body></HTML>", "", "abc").unwrap_err();
        assert!(err3.contains("HTML"), "{err3}");
    }

    #[test]
    fn parse_profile_accepts_yaml() {
        let v = parse_profile_content("proxies: []\n", "", "abc").unwrap();
        assert_eq!(v, json!({"proxies": []}));
    }

    #[test]
    fn parse_profile_rejects_malformed_yaml() {
        // 对照 TS parseProfileContent：语法错误抛出 `Failed to parse profile ...`。
        let err = parse_profile_content("proxies: [unclosed\n", "", "x").unwrap_err();
        assert!(err.contains("Failed to parse profile"), "{err}");
    }

    #[test]
    fn parse_profile_accepts_scalar_and_empty_yaml() {
        // 空的/标量 YAML 解析成功（转为 {}），与 TS `yaml.parse(...) || {}` 一致。
        assert_eq!(parse_profile_content("", "", "x").unwrap(), json!({}));
        assert_eq!(parse_profile_content("123", "", "x").unwrap(), json!({}));
        assert_eq!(
            parse_profile_content("just a string", "", "x").unwrap(),
            json!({})
        );
    }

    #[test]
    fn read_profile_missing_file_returns_empty_profile() {
        // 对照 TS getProfileStr：文件不存在时回退 defaultProfile（空 profile），不报错。
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("profiles").join("x.yaml");
        let v = read_profile(&missing, "", "x").unwrap();
        assert_eq!(v, json!({"proxies": [], "proxy-groups": [], "rules": []}));
    }

    #[test]
    fn parse_options_base_profile_null_falls_back() {
        // 对照 TS `options.baseProfile ?? getProfile(...)`：null 是 nullish，应视为缺失。
        let opts = parse_options(json!({"baseProfile": null}));
        assert!(opts.base_profile.is_none(), "{:?}", opts.base_profile);
    }

    #[test]
    fn rule_override_file_roundtrip() {
        // apply_rule_override 是 async，这里用 tokio 运行时跑一个简单场景。
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        // rule 文件路径 data/rules/abc.yaml
        let rules_dir = data_dir.join("rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(
            rules_dir.join("abc.yaml"),
            "prepend:\n  - 0,MATCH,DIRECT\nappend:\n  - RULE,EXTRA\ndelete:\n  - RULE,OLD\n",
        )
        .unwrap();

        let profile = json!({"rules": ["RULE,OLD", "RULE,KEEP"]});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(apply_rule_override(&data_dir, Some("abc"), profile));
        assert_eq!(
            out["rules"],
            json!(["MATCH,DIRECT", "RULE,KEEP", "RULE,EXTRA"])
        );
    }

    #[test]
    fn rule_override_preserves_non_string_rule_elements() {
        // 对照 TS：非字符串规则元素（数字）保留原样，不被强转成空串。
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let rules_dir = data_dir.join("rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(rules_dir.join("abc.yaml"), "prepend:\n  - 0,MATCH,DIRECT\n").unwrap();

        let profile = json!({"rules": ["MATCH,DIRECT", 123]});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(apply_rule_override(&data_dir, Some("abc"), profile));
        assert_eq!(out["rules"], json!(["MATCH,DIRECT", "MATCH,DIRECT", 123]));
    }

    #[test]
    fn rule_override_empty_current_id_falls_back_to_default() {
        // 对照 TS `rulePath(current || 'default')`：空串回退 "default"。
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let rules_dir = data_dir.join("rules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(rules_dir.join("default.yaml"), "append:\n  - RULE,EXTRA\n").unwrap();

        let profile = json!({"rules": ["RULE,KEEP"]});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(apply_rule_override(&data_dir, Some(""), profile));
        assert_eq!(out["rules"], json!(["RULE,KEEP", "RULE,EXTRA"]));
    }

    #[test]
    fn global_override_detects_truthy_global() {
        // 对照 TS `item.global`：`global: 1` 也算 global（truthy），不限于 true 布尔。
        let items = json!([
            { "id": "a", "global": true },
            { "id": "b", "global": 1 },
            { "id": "c", "global": false },
            { "id": "d" }
        ]);
        let ids = global_override_ids(items.as_array().unwrap());
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn profile_override_coerces_string_to_single_id() {
        // 对照 TS `?.override ?? []`：字符串 override 被当作单个元素。
        assert_eq!(
            coerce_profile_override_ids(Some(&json!(["a", "b"]))),
            vec!["a".to_string(), "b".to_string()]
        );
        assert_eq!(
            coerce_profile_override_ids(Some(&json!("x"))),
            vec!["x".to_string()]
        );
        assert_eq!(
            coerce_profile_override_ids(Some(&Value::Null)),
            Vec::<String>::new()
        );
        assert_eq!(coerce_profile_override_ids(None), Vec::<String>::new());
    }

    #[test]
    fn clean_dns_hijack_respects_tun_truthiness() {
        // 对照 TS：tun 为 null/false 时不清 dns-hijack。
        let mut p1 = json!({"tun": {"enable": true, "dns-hijack": ["any:53"]}});
        clean_dns_hijack_and_lan_allowed_ips(&mut p1, false);
        assert_eq!(p1["tun"]["dns-hijack"], json!([]));

        let mut p2 = json!({"tun": null, "dns-hijack": ["any:53"]});
        clean_dns_hijack_and_lan_allowed_ips(&mut p2, false);
        assert!(p2.get("tun").unwrap().is_null());
    }

    #[test]
    fn clean_lan_allowed_ips_deletes_falsy_or_empty() {
        // 对照 TS `!profile['lan-allowed-ips']?.length`：null / 空数组删除。
        let mut p1 = json!({"lan-allowed-ips": null});
        clean_dns_hijack_and_lan_allowed_ips(&mut p1, true);
        assert!(!p1.as_object().unwrap().contains_key("lan-allowed-ips"));

        let mut p2 = json!({"lan-allowed-ips": []});
        clean_dns_hijack_and_lan_allowed_ips(&mut p2, true);
        assert!(!p2.as_object().unwrap().contains_key("lan-allowed-ips"));

        let mut p3 = json!({"lan-allowed-ips": ["192.168.1.0/24"]});
        clean_dns_hijack_and_lan_allowed_ips(&mut p3, true);
        assert_eq!(p3["lan-allowed-ips"], json!(["192.168.1.0/24"]));
    }

    #[test]
    fn json_truthy_matches_js() {
        assert!(!json_truthy(&Value::Null));
        assert!(!json_truthy(&json!(false)));
        assert!(json_truthy(&json!(true)));
        assert!(!json_truthy(&json!(0)));
        assert!(json_truthy(&json!(1)));
        assert!(!json_truthy(&json!("")));
        assert!(json_truthy(&json!("yes")));
        assert!(!json_truthy(&json!([])));
        assert!(json_truthy(&json!([1])));
        assert!(!json_truthy(&json!({})));
        assert!(json_truthy(&json!({ "a": 1 })));
    }
}

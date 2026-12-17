use ipnet::IpNet;
use serde_json::{Value, json};
use std::net::IpAddr;

fn net(s: &str) -> Option<IpNet> {
    s.parse()
        .ok()
        .or_else(|| s.parse::<IpAddr>().ok().map(IpNet::from))
}
fn normalize(input: &str) -> Result<String, String> {
    let t = input
        .trim()
        .strip_suffix('.')
        .unwrap_or(input.trim())
        .to_ascii_lowercase();
    if let Some(n) = net(&t) {
        if n.trunc() != n {
            return Err(format!("网段应填写 {}", n.trunc()));
        }
        return Ok(if n.prefix_len() == n.max_prefix_len() {
            n.addr().to_string()
        } else {
            n.to_string()
        });
    }
    if t.len() > 253
        || !t.contains('.')
        || t.rsplit('.')
            .next()
            .is_none_or(|x| x.bytes().all(|c| c.is_ascii_digit()))
        || t.split('.').any(|p| {
            p.is_empty()
                || p.len() > 63
                || p.starts_with('-')
                || p.ends_with('-')
                || !p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return Err(format!("无效域名或 IP：{input}"));
    }
    Ok(t)
}
const BUILTINS: [&str; 4] = [
    "ts.net",
    "tailscale.com",
    "100.64.0.0/10",
    "fd7a:115c:a1e0::/48",
];
struct Row {
    target: String,
    mode: String,
    network: Option<IpNet>,
}
impl Row {
    fn matches(&self, t: &str) -> bool {
        match self.network {
            Some(n) => net(t).is_some_and(|x| n.contains(&x)),
            None => {
                t == self.target
                    || t.strip_suffix(&self.target)
                        .is_some_and(|s| s.ends_with('.'))
            }
        }
    }
}
fn compile(data: &Value) -> Result<Vec<Row>, String> {
    let mut rows = vec![];
    let mut entries = json!({});
    for t in BUILTINS {
        entries[t] = json!("bypass");
    }
    if let Some(map) = data.as_object() {
        for (k, v) in map {
            entries[normalize(k)?] = v.clone();
        }
    }
    for (k, v) in entries.as_object().ok_or("分流格式错误")? {
        let mode = match v.as_str() {
            Some("off") => continue,
            Some(m @ ("bypass" | "direct" | "proxy")) => m,
            _ => return Err(format!("分流方式错误：{k}")),
        };
        rows.push(Row {
            target: k.clone(),
            mode: mode.into(),
            network: net(k),
        });
    }
    rows.sort_by_key(|r| {
        std::cmp::Reverse(
            r.network
                .map_or(r.target.len(), |n| n.prefix_len() as usize),
        )
    });
    for child in rows.iter().filter(|r| r.mode != "bypass") {
        if let Some(parent) = rows
            .iter()
            .find(|r| r.mode == "bypass" && r.matches(&child.target))
        {
            return Err(format!(
                "{} 已绕过 App，请先修改这条上级规则",
                parent.target
            ));
        }
    }
    Ok(rows)
}
fn lookup<'a>(rows: &'a [Row], target: &str) -> Option<&'a str> {
    rows.iter()
        .find(|r| r.matches(target))
        .map(|r| r.target.as_str())
}
fn group(p: &Value) -> Option<&str> {
    p["proxy-groups"]
        .as_array()?
        .iter()
        .find(|g| {
            g["type"] == "select"
                && g["name"]
                    .as_str()
                    .is_some_and(|s| !s.contains(',') && !s.contains("直连") && !s.contains("拦截"))
                && (g["use"].is_array()
                    || g["include-all"] == true
                    || g["proxies"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v != "DIRECT" && v != "REJECT")))
        })
        .and_then(|g| g["name"].as_str())
}
#[tauri::command]
pub async fn routing_preview(data: Value, text: String, inspect: bool) -> Result<Value, String> {
    let rows = compile(&data)?;
    let targets = text
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(normalize)
        .collect::<Result<Vec<_>, _>>()?;
    let hit = targets.first().and_then(|t| lookup(&rows, t));
    let p = crate::factory::get_runtime_config();
    let mut observed = None;
    if inspect
        && let [target] = targets.as_slice()
        && let Ok(conns) = crate::mihomo_api::http("GET", "/connections", None).await
        && let Some(list) = conns["connections"].as_array()
    {
        observed=list.iter().find(|c|{let m=&c["metadata"];m["host"].as_str().is_some_and(|h|h.eq_ignore_ascii_case(target))||m["destinationIP"]==*target}).map(|c|json!({"rule":c["rule"],"chain":c["chains"],"ip":c["metadata"]["destinationIP"]}));
    }
    Ok(
        json!({"observed":observed,"targets":targets,"hit":hit,"group":group(&p),"builtins":BUILTINS,"mode":p["mode"]}),
    )
}
fn add(list: &mut Value, s: String) -> Result<(), String> {
    if list.is_null() {
        *list = json!([])
    }
    let a = list.as_array_mut().ok_or("分流目标列表格式错误")?;
    if !a.contains(&json!(s)) {
        a.insert(0, json!(s))
    }
    Ok(())
}
pub fn apply(p: &mut Value, data: &Value) -> Result<(), String> {
    let rows = compile(data)?;
    let proxy = group(p).map(str::to_owned);
    let mut rules = vec![];
    for r in rows {
        let t = &r.target;
        let dest = if r.mode == "proxy" {
            proxy.as_deref().unwrap_or("REJECT")
        } else {
            "DIRECT"
        };
        if let Some(n) = r.network {
            if r.mode == "bypass" && p["tun"]["enable"] == true {
                add(&mut p["tun"]["route-exclude-address"], n.to_string())?;
            }
            rules.push(json!(format!("IP-CIDR,{n},{dest},no-resolve")));
        } else {
            rules.push(json!(format!("DOMAIN-SUFFIX,{t},{dest}")));
            if r.mode == "bypass" && p["dns"].is_object() {
                let dns = &mut p["dns"];
                let key = format!("+.{t}");
                if !dns["nameserver-policy"].is_null() && !dns["nameserver-policy"].is_object() {
                    return Err("DNS 策略格式不支持合并".into());
                }
                dns["nameserver-policy"][&key] = json!("system");
                match dns["fake-ip-filter-mode"].as_str() {
                    Some("whitelist") => {}
                    Some("rule") => add(
                        &mut dns["fake-ip-filter"],
                        format!("DOMAIN-SUFFIX,{t},real-ip"),
                    )?,
                    _ => add(&mut dns["fake-ip-filter"], key)?,
                }
            }
        }
    }
    if let Some(old) = p.get_mut("rules").and_then(Value::as_array_mut) {
        if old.starts_with(&rules) {
            return Ok(());
        }
        rules.append(old);
        *old = rules;
    }
    Ok(())
}
pub fn bypass(list: &mut Vec<String>, data: &Value) {
    if let Ok(rows) = compile(data) {
        for r in rows.into_iter().filter(|r| r.mode == "bypass") {
            if r.network.is_none() {
                list.push(format!("*.{}", r.target))
            }
            list.push(r.target)
        }
    }
}
pub fn pac(script: String, data: &Value) -> String {
    let Ok(rows) = compile(data) else {
        return script;
    };
    let mut checks = String::new();
    for r in rows.into_iter().filter(|r| r.mode == "bypass") {
        let t = r.target;
        match r.network{Some(IpNet::V4(n))=>checks.push_str(&format!("if(ip!==null && ((ip & {})>>>0)==={})return 'DIRECT';\n",u32::from(n.netmask()),u32::from(n.network()))),Some(IpNet::V6(_))=>checks.push_str(&format!("if(h==='{t}' || (typeof isInNetEx==='function' && h.indexOf(':')>=0 && isInNetEx(h,'{t}')))return 'DIRECT';\n")),None=>checks.push_str(&format!("if(h==='{t}' || h.slice(-{})==='.{t}')return 'DIRECT';\n",t.len()+1))}
    }
    format!(
        r#"{script}
;(function(original){{FindProxyForURL=function(url,host){{
var h=host.toLowerCase().replace(/\.$/,'').replace(/^\[|\]$/g,''), a=h.split('.'),ip=null;
if(/^\d+\.\d+\.\d+\.\d+$/.test(h))ip=(a[0]<<24)|(a[1]<<16)|(a[2]<<8)|a[3];
{checks}return original(url,host);}};}})(FindProxyForURL);"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_builtin_removed_from_every_layer() {
        let d = json!({"ts.net":"off","100.64.0.0/10":"off"});
        let mut p = json!({"dns":{},"tun":{"enable":true},"rules":[]});
        apply(&mut p, &d).unwrap();
        let mut list = vec![];
        bypass(&mut list, &d);
        assert!(!list.contains(&"ts.net".to_string()));
        assert!(!pac(String::new(), &d).contains("'ts.net'"));
        assert!(p["dns"]["nameserver-policy"]["+.ts.net"].is_null());
        assert_eq!(
            p["tun"]["route-exclude-address"],
            json!(["fd7a:115c:a1e0::/48"])
        );
        assert_eq!(lookup(&compile(&d).unwrap(), "100.100.6.36"), None);
    }
    #[test]
    fn refuses_unreachable_exceptions() {
        for d in [
            json!({"private.ts.net":"proxy"}),
            json!({"100.100.6.36":"direct"}),
        ] {
            assert!(compile(&d).is_err());
        }
        let rows = compile(&json!({"192.0.2.0/24":"proxy","192.0.2.10":"direct"})).unwrap();
        assert_eq!(lookup(&rows, "192.0.2.10"), Some("192.0.2.10"));
        assert_eq!(lookup(&rows, "192.0.2.11"), Some("192.0.2.0/24"));
    }
    #[test]
    fn domain_boundary_and_specificity() {
        let rows = compile(&json!({"example.com":"direct","api.example.com":"proxy"})).unwrap();
        assert_eq!(lookup(&rows, "x.api.example.com"), Some("api.example.com"));
        assert_eq!(lookup(&rows, "badexample.com"), None);
        assert_eq!(lookup(&rows, "x.example.com"), Some("example.com"));
    }
    #[test]
    fn rejects_broken_targets() {
        for t in [
            "999.0.0.1",
            "a,,DIRECT",
            "*.x",
            "a..com",
            "10.1.2.3/8",
            "x.com:80",
            "10.0.0.0/33",
        ] {
            assert!(normalize(t).is_err(), "{t}");
        }
        assert_eq!(normalize(" Foo.COM. ").unwrap(), "foo.com");
    }
    #[test]
    fn runtime_keeps_subscription_and_dns() {
        let mut p = json!({"rules":["MATCH,REJECT"],"proxy-groups":[{"name":"Main","type":"select","proxies":["node"]}],"dns":{"fake-ip-filter":["+.lan"],"nameserver-policy":{"+.corp":"system"}},"tun":{"enable":true}});
        apply(
            &mut p,
            &json!({"a.org":"proxy","b.org":"direct","c.org":"bypass","192.0.2.5":"bypass"}),
        )
        .unwrap();
        let r = p["rules"].as_array().unwrap();
        for rule in [
            "DOMAIN-SUFFIX,a.org,Main",
            "DOMAIN-SUFFIX,b.org,DIRECT",
            "DOMAIN-SUFFIX,c.org,DIRECT",
            "IP-CIDR,192.0.2.5/32,DIRECT,no-resolve",
        ] {
            assert!(r.contains(&json!(rule)), "{rule}");
        }
        assert_eq!(r.last(), Some(&json!("MATCH,REJECT")));
        assert_eq!(p["dns"]["nameserver-policy"]["+.c.org"], "system");
        assert!(p["dns"]["nameserver-policy"]["+.b.org"].is_null());
        assert_eq!(p["dns"]["nameserver-policy"]["+.corp"], "system");
        for s in ["+.lan", "+.c.org"] {
            assert!(
                p["dns"]["fake-ip-filter"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(s))
            );
        }
        assert!(
            p["tun"]["route-exclude-address"]
                .as_array()
                .unwrap()
                .contains(&json!("192.0.2.5/32"))
        );
    }
    #[test]
    fn pac_executes_real_fallback() {
        let js = pac(
            "function FindProxyForURL(url,host){return 'PROXY localhost:8000';}".into(),
            &json!({"example.com":"bypass","192.0.2.0/24":"bypass"}),
        );
        let rt = rquickjs::Runtime::new().unwrap();
        let ctx = rquickjs::Context::full(&rt).unwrap();
        ctx.with(|ctx| {
            ctx.eval::<(), _>(js).unwrap();
            for (h, expected) in [
                ("foo.Example.com", "DIRECT"),
                ("badexample.com", "PROXY localhost:8000"),
                ("192.0.2.255", "DIRECT"),
                ("192.0.3.0", "PROXY localhost:8000"),
            ] {
                assert_eq!(
                    ctx.eval::<String, _>(format!("FindProxyForURL('', '{h}')"))
                        .unwrap(),
                    expected
                );
            }
        });
    }
}

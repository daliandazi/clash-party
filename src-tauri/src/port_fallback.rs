//! 内核入站端口回退，语义对照 `src/main/core/portFallback.ts`（L2 part A）。
//!
//! 端口被占用时，内核仍能启动但对应入站不会监听；系统代理会指向死端口。因此在启动前
//! 检查，被占用就换到附近的空闲端口并写回配置。

/// 内核入站端口在 mihomo.yaml 中的字段。`0` 表示该入站关闭，不参与检查。
pub const CORE_PORT_FIELDS: [&str; 5] = [
    "mixed-port",
    "socks-port",
    "port",
    "redir-port",
    "tproxy-port",
];

/// 一次端口回退：`field` 从 `from` 换到 `to`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortReassignment {
    pub field: &'static str,
    pub from: u16,
    pub to: u16,
}

/// 端口能否在 host 上绑定。只在 127.0.0.1 上探测：mihomo 绑 0.0.0.0 时，
/// 只要 127.0.0.1 上有人监听就一定冲突，反之则基本可用。
pub async fn is_port_free(port: u16, host: &str) -> bool {
    tokio::net::TcpListener::bind((host, port)).await.is_ok()
}

/// 为被占用的端口挑选替代端口：从原端口 +1 起找第一个可用且未被本次分配占用的端口。
/// 返回需要改动的字段；全部可用时返回空数组。
///
/// `is_free` 注入便于测试（对照 TS 的 `planPortReassignment(ports, isFree, maxProbe)`）。
pub async fn plan_port_reassignment(
    ports: &[(&'static str, u16)],
    is_free: impl Fn(u16) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>,
    max_probe: u16,
) -> Result<Vec<PortReassignment>, String> {
    let mut taken: std::collections::HashSet<u16> = std::collections::HashSet::new();
    for (_, port) in ports {
        if *port != 0 {
            taken.insert(*port);
        }
    }

    let mut changes: Vec<PortReassignment> = Vec::new();
    for (field, port) in ports {
        let port = *port;
        if port == 0 || is_free(port).await {
            continue;
        }

        let mut candidate = port;
        let mut found: Option<u16> = None;
        for _ in 0..max_probe {
            if candidate == 65535 {
                break;
            }
            candidate += 1;
            if taken.contains(&candidate) {
                continue;
            }
            if is_free(candidate).await {
                found = Some(candidate);
                break;
            }
        }
        let Some(found) = found else {
            return Err(format!("No free port found near {port} for {field}"));
        };
        taken.insert(found);
        changes.push(PortReassignment {
            field,
            from: port,
            to: found,
        });
    }
    Ok(changes)
}

/// 从 mihomo 配置 JSON 里提取端口字段（`0` 或缺失跳过）。
pub fn extract_ports(config: &serde_json::Value) -> Vec<(&'static str, u16)> {
    CORE_PORT_FIELDS
        .iter()
        .filter_map(|field| {
            config
                .get(*field)
                .and_then(|v| v.as_u64())
                .filter(|v| *v != 0 && *v <= 65535)
                .map(|v| (*field, v as u16))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::Pin;

    fn probe(
        busy: Vec<u16>,
    ) -> impl Fn(u16) -> Pin<Box<dyn std::future::Future<Output = bool> + Send>> {
        move |port| {
            let busy = busy.clone();
            Box::pin(async move { !busy.contains(&port) })
        }
    }

    #[tokio::test]
    async fn keeps_ports_that_are_free() {
        let plan = plan_port_reassignment(
            &[("mixed-port", 7890), ("socks-port", 7891), ("port", 7892)],
            probe(vec![]),
            200,
        )
        .await
        .unwrap();
        assert!(plan.is_empty());
    }

    #[tokio::test]
    async fn moves_occupied_ports_without_colliding() {
        let plan = plan_port_reassignment(
            &[("mixed-port", 7890), ("socks-port", 7891), ("port", 7892)],
            probe(vec![7890, 7891, 7892]),
            200,
        )
        .await
        .unwrap();
        assert_eq!(
            plan,
            vec![
                PortReassignment {
                    field: "mixed-port",
                    from: 7890,
                    to: 7893
                },
                PortReassignment {
                    field: "socks-port",
                    from: 7891,
                    to: 7894
                },
                PortReassignment {
                    field: "port",
                    from: 7892,
                    to: 7895
                },
            ]
        );
    }

    #[tokio::test]
    async fn ignores_disabled_inbounds() {
        let plan = plan_port_reassignment(
            &[("mixed-port", 7890), ("redir-port", 0), ("tproxy-port", 0)],
            probe(vec![]),
            200,
        )
        .await
        .unwrap();
        assert!(plan.is_empty());
    }

    #[tokio::test]
    async fn fails_loudly_instead_of_silently_keeping_dead_port() {
        let err = plan_port_reassignment(
            &[("mixed-port", 7890)],
            |_port| Box::pin(async move { false }),
            5,
        )
        .await
        .unwrap_err();
        assert!(err.contains("No free port"), "{err}");
    }

    #[tokio::test]
    async fn extracts_ports_skipping_zero_and_missing() {
        let c = serde_json::json!({
            "mixed-port": 7890,
            "redir-port": 0,
            "port": 70000,
        });
        let ports = extract_ports(&c);
        assert_eq!(ports, vec![("mixed-port", 7890)]);
    }
}

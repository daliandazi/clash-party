//! L3 part C：插件（.cpx）子系统，语义对照 `src/main/resolve/plugin/**`。
//!
//! 子模块拆分为纯逻辑与副作用两层：
//! - 纯逻辑（backoff/descriptor/net_guard/gateway_url/device）可直接单测；
//! - 网络/文件/钥匙串（http_client/discovery/oauth/vault/gateway/remote/file）
//!   通过注入的 trait/参数在测试中不发起真实网络。

pub mod backoff;
pub mod constants;
pub mod descriptor;
pub mod device;
pub mod discovery;
pub mod file;
pub mod gateway;
pub mod gateway_url;
pub mod http_client;
pub mod index;
pub mod net_guard;
pub mod oauth;
pub mod remote;
pub mod vault;

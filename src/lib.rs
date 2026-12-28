//! FrpCert：给 frpc 用的域名、证书与 HTTPS 代理管理面板。

pub mod acme;
pub mod api;
pub mod auth;
pub mod certs;
pub mod config;
pub mod custom_proxies;
pub mod db;
pub mod deploy;
pub mod domains;
pub mod events;
pub mod frpc;
pub mod frpc_config;
pub mod frpc_versions;
pub mod nginx;
pub mod nginx_versions;
pub mod notify;
pub mod settings;
pub mod tencent;

/// 安装进程级默认的 TLS 加密后端（ring）。
///
/// reqwest 用的是 `rustls-no-provider`，不自带后端；必须在创建任何 HTTP 客户端之前调用一次。
/// 重复调用无害（已安装时忽略）。
///
/// rustls 0.23.48 起把 ring 后端标为 deprecated，原因是 ring 不支持后量子密钥交换。
/// 这里是有意保留：本项目只和阿里云 DNS API、Let's Encrypt 通信，常规 ECDHE 已足够，
/// 而 aws-lc-rs 需要 cmake 构建。将来要后量子或 FIPS 时，改用 aws-lc-rs 即可
/// （`rustls/aws-lc-rs`、`reqwest/rustls`、`instant-acme/aws-lc-rs`）。
pub fn init_crypto() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
    });
}

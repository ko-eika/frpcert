//! 面板设置：存 `settings` 表（键值），未写入的键回落到代码里的默认值。
//! 所有可运行时调整的配置（云平台凭证、ACME、续签、检查间隔、frps、frpc…）都在这里，
//! 不再有环境变量兜底；环境变量只保留 `Config` 里的启动参数。
//!
//! 敏感字段：frps token 只写不读，API 只返回 `auth_token_set`。

use std::collections::HashMap;
use std::fmt;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::config::Config;

pub const KEY_FRPS_SERVER_ADDR: &str = "frps.server_addr";
pub const KEY_FRPS_SERVER_PORT: &str = "frps.server_port";
pub const KEY_FRPS_AUTH_TOKEN: &str = "frps.auth_token";
pub const KEY_FRPS_LOGIN_FAIL_EXIT: &str = "frps.login_fail_exit";
pub const KEY_ACME_EMAIL: &str = "acme.email";
pub const KEY_ACME_STAGING: &str = "acme.staging";
pub const KEY_RENEW_DAYS: &str = "renew.days_before";
/// 选用的 frpc 托管版本 `x.y.z`。
pub const KEY_FRPC_VERSION: &str = "frpc.version";
/// frpc 客户端通用配置（对应 frpc.toml 的 user / transport.* / log.level）。
pub const KEY_FRPC_USER: &str = "frpc.user";
pub const KEY_FRPC_TRANSPORT_PROTOCOL: &str = "frpc.transport.protocol";
pub const KEY_FRPC_TRANSPORT_POOL_COUNT: &str = "frpc.transport.pool_count";
pub const KEY_FRPC_TRANSPORT_TCP_MUX: &str = "frpc.transport.tcp_mux";
pub const KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL: &str = "frpc.transport.heartbeat_interval";
pub const KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT: &str = "frpc.transport.heartbeat_timeout";
pub const KEY_FRPC_TRANSPORT_TLS_ENABLE: &str = "frpc.transport.tls_enable";
pub const KEY_FRPC_LOG_LEVEL: &str = "frpc.log.level";
pub const KEY_FRPC_LOG_TO: &str = "frpc.log.to";
pub const KEY_FRPC_LOG_MAX_DAYS: &str = "frpc.log.max_days";
pub const KEY_FRPC_LOG_DISABLE_PRINT_COLOR: &str = "frpc.log.disable_print_color";
/// frpc 版本下载源（有序 URL 列表，JSON 数组）；未设置时使用内置官方源。
pub const KEY_FRPC_DOWNLOAD_BASES: &str = "frpc.download_bases";
/// frpc 版本列表 API（有序 URL 列表，JSON 数组）；未设置时使用内置 GitHub API。
pub const KEY_FRPC_RELEASES_APIS: &str = "frpc.releases_apis";
/// 内部状态：最近一次 frpc 配置应用结果（JSON，`ApplyResult`）；不通过设置接口暴露。
pub const KEY_FRPC_LAST_APPLY: &str = "frpc.last_apply";
/// frpc 内置 admin API（`webServer.*`）的监听端口；0 表示尚未分配，由首次 apply 选一个空闲端口保存。
/// 该 API 只绑定 127.0.0.1，供 `frpc reload` 热重载使用，不通过设置接口暴露。
pub const KEY_FRPC_ADMIN_PORT: &str = "frpc.admin_port";
pub const DEFAULT_FRPC_ADMIN_PORT: u16 = 17400;
/// frpc admin API 的用户名（密码由 `SESSION_SECRET` 派生，不落库）。
pub const FRPC_ADMIN_USER: &str = "frpcert";
/// 云平台 API 凭证（只存数据库；空字符串表示在面板里明确清除）。
pub const KEY_CLOUD_ALIYUN_KEY: &str = "cloud.aliyun_access_key_id";
pub const KEY_CLOUD_ALIYUN_SECRET: &str = "cloud.aliyun_access_key_secret";
pub const KEY_CLOUD_TENCENT_ID: &str = "cloud.tencent_secret_id";
pub const KEY_CLOUD_TENCENT_KEY: &str = "cloud.tencent_secret_key";
/// 后台证书检查间隔（秒）；未在面板设置时用默认值。
pub const KEY_CHECK_INTERVAL_SECS: &str = "renew.check_interval_secs";
pub const DEFAULT_CHECK_INTERVAL_SECS: i64 = 12 * 3600;
pub const MIN_CHECK_INTERVAL_SECS: i64 = 60;
pub const MAX_CHECK_INTERVAL_SECS: i64 = 7 * 86400;
/// Webhook 通知地址（只写不读：设置视图只暴露是否已配置）；支持企业微信 / 钉钉 / 飞书群机器人与通用 JSON。
pub const KEY_NOTIFY_WEBHOOK_URL: &str = "notify.webhook_url";
pub const MAX_WEBHOOK_URL_LEN: usize = 1024;
/// 内置 nginx 开关（默认关闭，可选开启）。
pub const KEY_NGINX_ENABLED: &str = "nginx.enabled";
/// nginx HTTP 监听端口（固定只绑定 `127.0.0.1`）。
pub const KEY_NGINX_HTTP_PORT: &str = "nginx.http_port";
/// 选用的托管 nginx 版本 `x.y.z`；空串表示使用系统自带 nginx。
pub const KEY_NGINX_VERSION: &str = "nginx.version";
/// nginx 版本下载源（有序 URL 列表，JSON 数组；包目录索引地址）。
pub const KEY_NGINX_DOWNLOAD_BASES: &str = "nginx.download_bases";
/// 内部状态：最近一次 nginx 配置应用结果（JSON，`ApplyResult`）；不通过设置接口暴露。
pub const KEY_NGINX_LAST_APPLY: &str = "nginx.last_apply";
pub const DEFAULT_NGINX_HTTP_PORT: u16 = 18080;
pub const MIN_NGINX_HTTP_PORT: u16 = 1024;
pub const MAX_NGINX_HTTP_PORT: u16 = 65535;
/// 事件日志保留天数；超过该天数的记录由后台任务清理。
pub const KEY_EVENTS_RETENTION_DAYS: &str = "events.retention_days";
pub const DEFAULT_EVENTS_RETENTION_DAYS: i64 = 90;
pub const MIN_EVENTS_RETENTION_DAYS: i64 = 1;
pub const MAX_EVENTS_RETENTION_DAYS: i64 = 3650;
/// 证书到期提醒阈值：剩余天数 ≤ 该值时每天写入一条提醒事件（并触发 Webhook 通知）。
pub const EXPIRY_REMINDER_DAYS: i64 = 7;
/// 凭证来源：系统设置 / 未配置（只用于展示，不含任何值）。
pub const CREDENTIAL_SOURCE_SETTINGS: &str = "settings";
pub const CREDENTIAL_SOURCE_NONE: &str = "none";
/// ACME / 续签相关默认值（可在「系统设置」里改）。
pub const DEFAULT_ACME_STAGING: bool = false;
pub const DEFAULT_RENEW_DAYS: i64 = 30;

pub const DEFAULT_FRPS_PORT: u16 = 7000;
pub const DEFAULT_TRANSPORT_PROTOCOL: &str = "tcp";
pub const DEFAULT_TRANSPORT_POOL_COUNT: i64 = 0;
pub const DEFAULT_TRANSPORT_TCP_MUX: bool = true;
pub const DEFAULT_HEARTBEAT_INTERVAL: i64 = 30;
pub const DEFAULT_HEARTBEAT_TIMEOUT: i64 = 90;
pub const DEFAULT_TRANSPORT_TLS_ENABLE: bool = true;
pub const DEFAULT_LOG_LEVEL: &str = "info";
pub const DEFAULT_LOG_TO: &str = "";
pub const DEFAULT_LOG_MAX_DAYS: i64 = 3;
pub const DEFAULT_LOG_DISABLE_PRINT_COLOR: bool = false;
pub const TRANSPORT_PROTOCOLS: &[&str] = &["tcp", "kcp", "quic", "websocket", "wss"];
pub const LOG_LEVELS: &[&str] = &["trace", "debug", "info", "warn", "error"];
/// 下载源 / 版本列表源最多可配置的数量。
pub const MAX_VERSION_SOURCES: usize = 8;
/// 单个版本源 URL 的最大长度。
pub const MAX_SOURCE_URL_LEN: usize = 512;

/// frpc 与 frps 之间网络层的配置（对应 frpc.toml 的 `transport.*`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransportSettings {
    pub protocol: String,
    pub pool_count: i64,
    pub tcp_mux: bool,
    pub heartbeat_interval: i64,
    pub heartbeat_timeout: i64,
    pub tls_enable: bool,
}

impl Default for TransportSettings {
    fn default() -> Self {
        Self {
            protocol: DEFAULT_TRANSPORT_PROTOCOL.to_string(),
            pool_count: DEFAULT_TRANSPORT_POOL_COUNT,
            tcp_mux: DEFAULT_TRANSPORT_TCP_MUX,
            heartbeat_interval: DEFAULT_HEARTBEAT_INTERVAL,
            heartbeat_timeout: DEFAULT_HEARTBEAT_TIMEOUT,
            tls_enable: DEFAULT_TRANSPORT_TLS_ENABLE,
        }
    }
}

/// 完整设置（含 token 明文，仅后端内部使用，不直接序列化给前端）。
#[derive(Clone)]
pub struct Settings {
    pub frps_server_addr: String,
    pub frps_server_port: u16,
    pub frps_auth_token: String,
    pub frps_login_fail_exit: bool,
    pub acme_email: String,
    pub acme_staging: bool,
    pub renew_days_before: i64,
    /// 选用的托管版本号 `x.y.z`（见 `frpc_versions`）；空串表示尚未选择。
    pub frpc_version: String,
    /// frpc.toml 的 `user`（空表示不设置）。
    pub frpc_user: String,
    /// frpc.toml 的 `transport.*`。
    pub frpc_transport: TransportSettings,
    /// frpc.toml 的 `log.level`。
    pub frpc_log_level: String,
    /// frpc.toml 的 `log.to`（空表示输出到 stdout）。
    pub frpc_log_to: String,
    /// frpc.toml 的 `log.maxDays`（默认 3）。
    pub frpc_log_max_days: i64,
    /// frpc.toml 的 `log.disablePrintColor`（默认 false）。
    pub frpc_log_disable_print_color: bool,
    /// frpc.toml 的 `webServer.port`（仅绑定 127.0.0.1）；0 表示尚未分配。
    pub frpc_admin_port: u16,
    /// frpc.toml 的 `webServer.password`：由 `SESSION_SECRET` 派生，稳定且不落库。
    pub frpc_admin_password: String,
    /// frpc 版本下载源（按顺序尝试，前一个失败自动换下一个；至少一项）。
    pub frpc_download_bases: Vec<String>,
    /// frpc 版本列表 API（按顺序尝试，前一个失败自动换下一个；至少一项）。
    pub frpc_releases_apis: Vec<String>,
    /// 阿里云 RAM AK/SK（`None` = 未在面板写过；`Some("")` = 明确清除）。
    pub ali_key: Option<String>,
    pub ali_secret: Option<String>,
    /// 腾讯云 API 密钥（语义同上）。
    pub tencent_secret_id: Option<String>,
    pub tencent_secret_key: Option<String>,
    /// 后台证书检查间隔（秒）。
    pub check_interval_secs: i64,
    /// Webhook 通知地址（空串表示未配置）；只写不读，不进设置视图与调试输出。
    pub notify_webhook_url: String,
    /// 事件日志保留天数。
    pub events_retention_days: i64,
    /// 是否启用内置 nginx（默认关闭）。
    pub nginx_enabled: bool,
    /// 内置 nginx 的 HTTP 监听端口（只绑定 127.0.0.1）。
    pub nginx_http_port: u16,
    /// 选用的托管 nginx 版本 `x.y.z`；空串表示使用系统自带 nginx。
    pub nginx_version: String,
    /// nginx 版本下载源（按顺序尝试，前一个失败自动换下一个）。
    pub nginx_download_bases: Vec<String>,
}

/// 由 `SESSION_SECRET` 派生 frpc admin API 密码：稳定（重启后不变），不写入数据库或配置展示。
pub fn derive_frpc_admin_password(session_secret: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("frpcert.frpc-admin:{session_secret}").as_bytes());
    let mut out = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 生效的云平台 API 凭证（系统设置优先，未写过时回落环境变量；密钥不进入 Debug 输出）。
#[derive(Clone, Default)]
pub struct CloudCredentials {
    pub aliyun: Option<(String, String)>,
    pub tencent: Option<(String, String)>,
}

impl fmt::Debug for CloudCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redact = |value: &Option<(String, String)>| match value {
            Some(_) => "<configured>",
            None => "<unset>",
        };
        f.debug_struct("CloudCredentials")
            .field("aliyun", &redact(&self.aliyun))
            .field("tencent", &redact(&self.tencent))
            .finish()
    }
}

impl CloudCredentials {
    /// 已具备完整凭证的 DNS 服务商标识（`aliyun` / `tencent`）。
    pub fn dns_providers(&self) -> Vec<String> {
        let mut list = Vec::new();
        if self.aliyun.is_some() {
            list.push("aliyun".to_string());
        }
        if self.tencent.is_some() {
            list.push("tencent".to_string());
        }
        list
    }
}

/// 手写 `Debug`：frps token 不进入任何调试/日志输出。
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("frps_server_addr", &self.frps_server_addr)
            .field("frps_server_port", &self.frps_server_port)
            .field(
                "frps_auth_token",
                &if self.frps_auth_token.is_empty() {
                    "<unset>"
                } else {
                    "<redacted>"
                },
            )
            .field("frps_login_fail_exit", &self.frps_login_fail_exit)
            .field("acme_email", &self.acme_email)
            .field("acme_staging", &self.acme_staging)
            .field("renew_days_before", &self.renew_days_before)
            .field("frpc_version", &self.frpc_version)
            .field("frpc_user", &self.frpc_user)
            .field("frpc_transport", &self.frpc_transport)
            .field("frpc_log_level", &self.frpc_log_level)
            .field("frpc_log_to", &self.frpc_log_to)
            .field("frpc_log_max_days", &self.frpc_log_max_days)
            .field(
                "frpc_log_disable_print_color",
                &self.frpc_log_disable_print_color,
            )
            .field("frpc_admin_port", &self.frpc_admin_port)
            .field(
                "frpc_admin_password",
                &if self.frpc_admin_password.is_empty() {
                    "<unset>"
                } else {
                    "<redacted>"
                },
            )
            .field("frpc_download_bases", &self.frpc_download_bases)
            .field("frpc_releases_apis", &self.frpc_releases_apis)
            .field("ali_key", &redact_optional(&self.ali_key))
            .field("ali_secret", &redact_optional(&self.ali_secret))
            .field(
                "tencent_secret_id",
                &redact_optional(&self.tencent_secret_id),
            )
            .field(
                "tencent_secret_key",
                &redact_optional(&self.tencent_secret_key),
            )
            .field("check_interval_secs", &self.check_interval_secs)
            .field(
                "notify_webhook_url",
                &if self.notify_webhook_url.is_empty() {
                    "<unset>"
                } else {
                    "<redacted>"
                },
            )
            .field("events_retention_days", &self.events_retention_days)
            .field("nginx_enabled", &self.nginx_enabled)
            .field("nginx_http_port", &self.nginx_http_port)
            .field("nginx_version", &self.nginx_version)
            .field("nginx_download_bases", &self.nginx_download_bases)
            .finish()
    }
}

fn redact_optional(value: &Option<String>) -> &'static str {
    match value {
        None => "<unset>",
        Some(raw) if raw.trim().is_empty() => "<empty>",
        Some(_) => "<redacted>",
    }
}

/// 对前端可见的设置视图：token 只暴露「是否已设置」。
#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub frps: FrpsView,
    pub acme: AcmeView,
    pub renew: RenewView,
    /// 通知与事件日志：Webhook 是否已配置（不回显地址）+ 事件保留天数。
    pub notify: NotifyView,
    pub frpc: FrpcView,
    /// 运行环境（只读，来自环境变量）：用于配置引导，**只暴露是否已设置，不含任何密钥内容**。
    pub env: EnvView,
}

/// 通知与日志视图：Webhook 地址只写不读，只给是否已配置。
#[derive(Debug, Clone, Serialize)]
pub struct NotifyView {
    pub webhook_set: bool,
    pub retention_days: i64,
}

/// 来自环境变量的只读信息。密钥一律只给「是否已设置」。
#[derive(Debug, Clone, Serialize)]
pub struct EnvView {
    pub listen_addr: String,
    /// 访问路径前缀（`BASE_PATH`）：默认 `/frpcert`，空串表示显式挂到根路径。
    pub base_path: String,
    pub data_dir: String,
    pub admin_user: String,
    /// 阿里云 AK 是否已设置（来自系统设置）。
    pub ali_key_set: bool,
    pub ali_secret_set: bool,
    /// 阿里云凭证来源：`settings` / `none`。
    pub ali_source: String,
    pub tencent_secret_id_set: bool,
    pub tencent_secret_key_set: bool,
    /// 腾讯云凭证来源：`settings` / `none`。
    pub tencent_source: String,
    /// 腾讯云 API 凭证是否齐全。
    pub tencent_ready: bool,
    /// 已具备凭证的自动签发 DNS 服务商（`aliyun` / `tencent`）。
    pub dns_providers: Vec<String>,
    /// 证书签发实现是否可用（至少一个 DNS 服务商凭证齐全且客户端初始化成功）。
    /// 默认按凭证推断；接口层会用真实的 provider 状态覆盖。
    pub cert_provider_ready: bool,
    /// 证书检查间隔（秒），来自系统设置。
    pub check_interval_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrpcView {
    /// 选中的 frpc 托管版本 `x.y.z`。
    pub version: String,
    pub user: String,
    pub transport: TransportView,
    pub log: LogView,
    pub download: DownloadView,
}

/// 版本下载源 / 版本列表源视图。`bases`、`releases_apis` 是生效中的有序列表
/// （保存值；未保存过时等于环境变量/内置默认值）。
#[derive(Debug, Clone, Serialize)]
pub struct DownloadView {
    pub bases: Vec<String>,
    pub releases_apis: Vec<String>,
    /// 环境变量 / 内置默认下载源（「恢复默认」用）。
    pub default_base: String,
    /// 环境变量 / 内置默认版本列表 API（「恢复默认」用）。
    pub default_releases_api: String,
    /// 生效列表是否与默认不同。
    pub customized: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransportView {
    pub protocol: String,
    pub pool_count: i64,
    pub tcp_mux: bool,
    pub heartbeat_interval: i64,
    pub heartbeat_timeout: i64,
    pub tls_enable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogView {
    pub level: String,
    /// 日志文件路径；空表示输出到控制台（stdout）。
    pub to: String,
    pub max_days: i64,
    pub disable_print_color: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrpsView {
    pub server_addr: String,
    pub server_port: u16,
    pub auth_token_set: bool,
    pub login_fail_exit: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AcmeView {
    pub email: String,
    pub staging: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenewView {
    pub days_before: i64,
    /// 后台证书检查间隔（秒）；保存后立即生效。
    pub check_interval_secs: i64,
}

fn parse_bool_setting(raw: &str) -> Option<bool> {
    match raw.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

impl Settings {
    pub async fn load(pool: &SqlitePool, config: &Config) -> Result<Self, sqlx::Error> {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
            .fetch_all(pool)
            .await?;
        let map: HashMap<String, String> = rows.into_iter().collect();
        let get = |key: &str| map.get(key).cloned();
        let get_bool = |key: &str| get(key).and_then(|value| parse_bool_setting(&value));
        let get_i64 = |key: &str| get(key).and_then(|value| value.trim().parse::<i64>().ok());

        let transport = TransportSettings {
            protocol: get(KEY_FRPC_TRANSPORT_PROTOCOL)
                .and_then(|value| validate_transport_protocol(&value).ok())
                .unwrap_or_else(|| DEFAULT_TRANSPORT_PROTOCOL.to_string()),
            pool_count: get_i64(KEY_FRPC_TRANSPORT_POOL_COUNT)
                .and_then(|value| validate_transport_pool_count(value).ok())
                .unwrap_or(DEFAULT_TRANSPORT_POOL_COUNT),
            tcp_mux: get_bool(KEY_FRPC_TRANSPORT_TCP_MUX).unwrap_or(DEFAULT_TRANSPORT_TCP_MUX),
            heartbeat_interval: get_i64(KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL)
                .and_then(|value| validate_heartbeat_interval(value).ok())
                .unwrap_or(DEFAULT_HEARTBEAT_INTERVAL),
            heartbeat_timeout: get_i64(KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT)
                .and_then(|value| validate_heartbeat_timeout(value).ok())
                .unwrap_or(DEFAULT_HEARTBEAT_TIMEOUT),
            tls_enable: get_bool(KEY_FRPC_TRANSPORT_TLS_ENABLE)
                .unwrap_or(DEFAULT_TRANSPORT_TLS_ENABLE),
        };

        let frpc_download_bases = stored_source_list(get(KEY_FRPC_DOWNLOAD_BASES))
            .map(|list| {
                list.iter()
                    .map(|raw| crate::frpc_versions::source_display(raw))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| {
                vec![crate::frpc_versions::source_display(
                    crate::frpc_versions::DEFAULT_FRP_DOWNLOAD_BASE,
                )]
            });
        let frpc_releases_apis = stored_source_list(get(KEY_FRPC_RELEASES_APIS))
            .unwrap_or_else(|| vec![crate::frpc_versions::DEFAULT_FRP_RELEASES_API.to_string()]);

        Ok(Self {
            frps_server_addr: get(KEY_FRPS_SERVER_ADDR).unwrap_or_default(),
            frps_server_port: get(KEY_FRPS_SERVER_PORT)
                .and_then(|value| value.trim().parse().ok())
                .filter(|port| *port != 0)
                .unwrap_or(DEFAULT_FRPS_PORT),
            frps_auth_token: get(KEY_FRPS_AUTH_TOKEN).unwrap_or_default(),
            frps_login_fail_exit: get_bool(KEY_FRPS_LOGIN_FAIL_EXIT).unwrap_or(false),
            acme_email: get(KEY_ACME_EMAIL).unwrap_or_default(),
            acme_staging: get_bool(KEY_ACME_STAGING).unwrap_or(DEFAULT_ACME_STAGING),
            renew_days_before: get_i64(KEY_RENEW_DAYS)
                .filter(|days| (1..=365).contains(days))
                .unwrap_or(DEFAULT_RENEW_DAYS),
            frpc_version: get(KEY_FRPC_VERSION)
                .and_then(|value| validate_frpc_version_selection(&value).ok())
                .unwrap_or_default(),
            frpc_user: get(KEY_FRPC_USER)
                .and_then(|value| validate_frpc_user(&value).ok())
                .unwrap_or_default(),
            frpc_transport: transport,
            frpc_log_level: get(KEY_FRPC_LOG_LEVEL)
                .and_then(|value| validate_log_level(&value).ok())
                .unwrap_or_else(|| DEFAULT_LOG_LEVEL.to_string()),
            frpc_log_to: get(KEY_FRPC_LOG_TO)
                .and_then(|value| validate_log_to(&value).ok())
                .unwrap_or_default(),
            frpc_log_max_days: get_i64(KEY_FRPC_LOG_MAX_DAYS)
                .and_then(|value| validate_log_max_days(value).ok())
                .unwrap_or(DEFAULT_LOG_MAX_DAYS),
            frpc_log_disable_print_color: get_bool(KEY_FRPC_LOG_DISABLE_PRINT_COLOR)
                .unwrap_or(DEFAULT_LOG_DISABLE_PRINT_COLOR),
            frpc_admin_port: get(KEY_FRPC_ADMIN_PORT)
                .and_then(|value| value.trim().parse::<u16>().ok())
                .filter(|port| *port != 0)
                .unwrap_or(0),
            frpc_admin_password: derive_frpc_admin_password(&config.session_secret),
            frpc_download_bases,
            frpc_releases_apis,
            ali_key: get(KEY_CLOUD_ALIYUN_KEY),
            ali_secret: get(KEY_CLOUD_ALIYUN_SECRET),
            tencent_secret_id: get(KEY_CLOUD_TENCENT_ID),
            tencent_secret_key: get(KEY_CLOUD_TENCENT_KEY),
            check_interval_secs: get_i64(KEY_CHECK_INTERVAL_SECS)
                .filter(|secs| validate_check_interval(*secs).is_ok())
                .unwrap_or(DEFAULT_CHECK_INTERVAL_SECS),
            notify_webhook_url: get(KEY_NOTIFY_WEBHOOK_URL)
                .and_then(|raw| validate_webhook_url(&raw).ok())
                .unwrap_or_default(),
            events_retention_days: get_i64(KEY_EVENTS_RETENTION_DAYS)
                .filter(|days| validate_events_retention_days(*days).is_ok())
                .unwrap_or(DEFAULT_EVENTS_RETENTION_DAYS),
            nginx_enabled: get_bool(KEY_NGINX_ENABLED).unwrap_or(false),
            nginx_http_port: get(KEY_NGINX_HTTP_PORT)
                .and_then(|value| value.trim().parse::<u16>().ok())
                .filter(|port| validate_nginx_http_port(*port).is_ok())
                .unwrap_or(DEFAULT_NGINX_HTTP_PORT),
            nginx_version: get(KEY_NGINX_VERSION)
                .and_then(|value| crate::nginx_versions::normalize_version(&value).ok())
                .unwrap_or_default(),
            nginx_download_bases: stored_source_list(get(KEY_NGINX_DOWNLOAD_BASES)).unwrap_or_else(
                || vec![crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string()],
            ),
        })
    }

    /// 当前生效的云平台凭证：只看系统设置（空串 / 未设置都视为未配置）。
    pub fn effective_cloud(&self) -> CloudCredentials {
        let pair = |first: &Option<String>, second: &Option<String>| match (first, second) {
            (Some(a), Some(b)) => {
                let (a, b) = (a.trim(), b.trim());
                (!a.is_empty() && !b.is_empty()).then(|| (a.to_string(), b.to_string()))
            }
            _ => None,
        };
        CloudCredentials {
            aliyun: pair(&self.ali_key, &self.ali_secret),
            tencent: pair(&self.tencent_secret_id, &self.tencent_secret_key),
        }
    }

    /// 生效的 frpc admin API 端口（尚未分配时展示默认值）。
    pub fn frpc_admin_port_or_default(&self) -> u16 {
        if self.frpc_admin_port == 0 {
            DEFAULT_FRPC_ADMIN_PORT
        } else {
            self.frpc_admin_port
        }
    }

    pub async fn save(&self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        let mut entries: Vec<(&str, String)> = vec![
            (KEY_FRPS_SERVER_ADDR, self.frps_server_addr.clone()),
            (KEY_FRPS_SERVER_PORT, self.frps_server_port.to_string()),
            (KEY_FRPS_AUTH_TOKEN, self.frps_auth_token.clone()),
            (
                KEY_FRPS_LOGIN_FAIL_EXIT,
                self.frps_login_fail_exit.to_string(),
            ),
            (KEY_ACME_EMAIL, self.acme_email.clone()),
            (KEY_ACME_STAGING, self.acme_staging.to_string()),
            (KEY_RENEW_DAYS, self.renew_days_before.to_string()),
            (KEY_FRPC_VERSION, self.frpc_version.clone()),
            (KEY_FRPC_USER, self.frpc_user.clone()),
            (
                KEY_FRPC_TRANSPORT_PROTOCOL,
                self.frpc_transport.protocol.clone(),
            ),
            (
                KEY_FRPC_TRANSPORT_POOL_COUNT,
                self.frpc_transport.pool_count.to_string(),
            ),
            (
                KEY_FRPC_TRANSPORT_TCP_MUX,
                self.frpc_transport.tcp_mux.to_string(),
            ),
            (
                KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL,
                self.frpc_transport.heartbeat_interval.to_string(),
            ),
            (
                KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT,
                self.frpc_transport.heartbeat_timeout.to_string(),
            ),
            (
                KEY_FRPC_TRANSPORT_TLS_ENABLE,
                self.frpc_transport.tls_enable.to_string(),
            ),
            (KEY_FRPC_LOG_LEVEL, self.frpc_log_level.clone()),
            (KEY_FRPC_LOG_TO, self.frpc_log_to.clone()),
            (KEY_FRPC_LOG_MAX_DAYS, self.frpc_log_max_days.to_string()),
            (
                KEY_FRPC_LOG_DISABLE_PRINT_COLOR,
                self.frpc_log_disable_print_color.to_string(),
            ),
            (
                KEY_FRPC_DOWNLOAD_BASES,
                serde_json::to_string(&self.frpc_download_bases)
                    .unwrap_or_else(|_| "[]".to_string()),
            ),
            (
                KEY_FRPC_RELEASES_APIS,
                serde_json::to_string(&self.frpc_releases_apis)
                    .unwrap_or_else(|_| "[]".to_string()),
            ),
            (
                KEY_CHECK_INTERVAL_SECS,
                self.check_interval_secs.to_string(),
            ),
            (KEY_NOTIFY_WEBHOOK_URL, self.notify_webhook_url.clone()),
            (
                KEY_EVENTS_RETENTION_DAYS,
                self.events_retention_days.to_string(),
            ),
            (KEY_NGINX_ENABLED, self.nginx_enabled.to_string()),
            (KEY_NGINX_HTTP_PORT, self.nginx_http_port.to_string()),
            (KEY_NGINX_VERSION, self.nginx_version.clone()),
            (
                KEY_NGINX_DOWNLOAD_BASES,
                serde_json::to_string(&self.nginx_download_bases)
                    .unwrap_or_else(|_| "[]".to_string()),
            ),
        ];
        // admin 端口只在已分配时写回，避免把尚未分配状态覆盖成 0。
        if self.frpc_admin_port != 0 {
            entries.push((KEY_FRPC_ADMIN_PORT, self.frpc_admin_port.to_string()));
        }
        // 云凭证：只在面板里改动过（Some）时才写，未改动保持原值。
        if let Some(value) = &self.ali_key {
            entries.push((KEY_CLOUD_ALIYUN_KEY, value.clone()));
        }
        if let Some(value) = &self.ali_secret {
            entries.push((KEY_CLOUD_ALIYUN_SECRET, value.clone()));
        }
        if let Some(value) = &self.tencent_secret_id {
            entries.push((KEY_CLOUD_TENCENT_ID, value.clone()));
        }
        if let Some(value) = &self.tencent_secret_key {
            entries.push((KEY_CLOUD_TENCENT_KEY, value.clone()));
        }
        let mut tx = pool.begin().await?;
        for (key, value) in entries {
            sqlx::query(
                "INSERT INTO settings (key, value) VALUES (?, ?) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }

    pub fn view(&self, config: &Config) -> SettingsView {
        // 默认源按「releases 地址」展示（`.../releases`）；download 前缀与 releases 地址视为同一源。
        let default_base =
            crate::frpc_versions::source_display(crate::frpc_versions::DEFAULT_FRP_DOWNLOAD_BASE);
        let default_releases_api = crate::frpc_versions::DEFAULT_FRP_RELEASES_API.to_string();
        let same_base = self.frpc_download_bases.len() == 1
            && crate::frpc_versions::resolve_source(&self.frpc_download_bases[0]).download_base
                == crate::frpc_versions::resolve_source(
                    crate::frpc_versions::DEFAULT_FRP_DOWNLOAD_BASE,
                )
                .download_base;
        let customized = !(same_base
            && self.frpc_releases_apis.len() == 1
            && self.frpc_releases_apis[0] == default_releases_api);
        let cloud = self.effective_cloud();
        let ali_ready = cloud.aliyun.is_some();
        let ali_key_set = self
            .ali_key
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let ali_secret_set = self
            .ali_secret
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let tencent_ready = cloud.tencent.is_some();
        let tencent_id_set = self
            .tencent_secret_id
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let tencent_key_set = self
            .tencent_secret_key
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let ali_source = if self.ali_key.is_some() || self.ali_secret.is_some() {
            CREDENTIAL_SOURCE_SETTINGS
        } else {
            CREDENTIAL_SOURCE_NONE
        };
        let tencent_source =
            if self.tencent_secret_id.is_some() || self.tencent_secret_key.is_some() {
                CREDENTIAL_SOURCE_SETTINGS
            } else {
                CREDENTIAL_SOURCE_NONE
            };
        let mut dns_providers = Vec::new();
        if ali_ready {
            dns_providers.push("aliyun".to_string());
        }
        if tencent_ready {
            dns_providers.push("tencent".to_string());
        }
        SettingsView {
            frps: FrpsView {
                server_addr: self.frps_server_addr.clone(),
                server_port: self.frps_server_port,
                auth_token_set: !self.frps_auth_token.is_empty(),
                login_fail_exit: self.frps_login_fail_exit,
            },
            acme: AcmeView {
                email: self.acme_email.clone(),
                staging: self.acme_staging,
            },
            renew: RenewView {
                days_before: self.renew_days_before,
                check_interval_secs: self.check_interval_secs,
            },
            notify: NotifyView {
                webhook_set: !self.notify_webhook_url.is_empty(),
                retention_days: self.events_retention_days,
            },
            frpc: FrpcView {
                version: self.frpc_version.clone(),
                user: self.frpc_user.clone(),
                transport: TransportView {
                    protocol: self.frpc_transport.protocol.clone(),
                    pool_count: self.frpc_transport.pool_count,
                    tcp_mux: self.frpc_transport.tcp_mux,
                    heartbeat_interval: self.frpc_transport.heartbeat_interval,
                    heartbeat_timeout: self.frpc_transport.heartbeat_timeout,
                    tls_enable: self.frpc_transport.tls_enable,
                },
                log: LogView {
                    level: self.frpc_log_level.clone(),
                    to: self.frpc_log_to.clone(),
                    max_days: self.frpc_log_max_days,
                    disable_print_color: self.frpc_log_disable_print_color,
                },
                download: DownloadView {
                    bases: self.frpc_download_bases.clone(),
                    releases_apis: self.frpc_releases_apis.clone(),
                    default_base,
                    default_releases_api,
                    customized,
                },
            },
            env: EnvView {
                listen_addr: config.listen_addr.clone(),
                base_path: config.base_path.clone(),
                data_dir: config.data_dir.display().to_string(),
                admin_user: config.admin_user.clone(),
                ali_key_set,
                ali_secret_set,
                ali_source: ali_source.to_string(),
                tencent_secret_id_set: tencent_id_set,
                tencent_secret_key_set: tencent_key_set,
                tencent_source: tencent_source.to_string(),
                tencent_ready,
                dns_providers,
                cert_provider_ready: ali_ready || tencent_ready,
                check_interval_secs: self.check_interval_secs.max(0) as u64,
            },
        }
    }
}

/// 读取任意 settings 键（内部状态用，不进入 API 视图）。
pub async fn get_value(pool: &SqlitePool, key: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
}

/// 写入任意 settings 键（内部状态用；`Settings::save` 只写已知键，不会覆盖其他键）。
pub async fn set_value(pool: &SqlitePool, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// 校验 frps 服务器地址：为空表示尚未配置；否则必须是主机名或 IP，不带协议/端口/路径。
pub fn validate_server_addr(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 253 || value.contains("://") || value.contains('/') || value.contains(' ') {
        return Err("服务器地址应为域名或 IP，不带协议、端口和路径".into());
    }
    let host = value.trim_start_matches('[').trim_end_matches(']');
    let is_ip =
        host.parse::<std::net::Ipv4Addr>().is_ok() || host.parse::<std::net::Ipv6Addr>().is_ok();
    if is_ip || crate::domains::is_valid_hostname(value) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(format!("服务器地址不合法：{raw}"))
    }
}

/// 校验 ACME 邮箱：允许为空。
pub fn validate_email(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    let Some((local, domain)) = value.split_once('@') else {
        return Err("邮箱格式不合法".into());
    };
    if local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || value.contains(char::is_whitespace)
        || value.contains('@') && value.matches('@').count() > 1
    {
        return Err("邮箱格式不合法".into());
    }
    Ok(value.to_string())
}

pub fn validate_port(port: u16) -> Result<u16, String> {
    if port == 0 {
        return Err("端口应在 1..=65535 之间".into());
    }
    Ok(port)
}

pub fn validate_renew_days(days: i64) -> Result<i64, String> {
    if !(1..=365).contains(&days) {
        return Err("提前续签天数应在 1..=365 之间".into());
    }
    Ok(days)
}

/// 校验后台证书检查间隔（秒）：1 分钟 ..= 7 天。
/// 校验 nginx HTTP 监听端口：1024–65535（避免占用特权端口与 8100 面板端口由 API 另行校验）。
pub fn validate_nginx_http_port(port: u16) -> Result<u16, String> {
    if !(MIN_NGINX_HTTP_PORT..=MAX_NGINX_HTTP_PORT).contains(&port) {
        return Err(format!(
            "nginx HTTP 端口必须在 {MIN_NGINX_HTTP_PORT}–{MAX_NGINX_HTTP_PORT} 之间"
        ));
    }
    Ok(port)
}

pub fn validate_check_interval(secs: i64) -> Result<i64, String> {
    if !(MIN_CHECK_INTERVAL_SECS..=MAX_CHECK_INTERVAL_SECS).contains(&secs) {
        return Err("证书检查间隔应在 1 分钟到 7 天之间".into());
    }
    Ok(secs)
}

/// 校验云平台 API 凭证字段：允许为空（表示不修改）；否则不能含空白或控制字符，最长 256。
pub fn validate_credential(raw: &str, label: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 256 {
        return Err(format!("{label}过长（最多 256 个字符）"));
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(format!("{label}不能包含空白或控制字符"));
    }
    Ok(value.to_string())
}

/// 校验 Webhook 通知地址：允许为空（表示不修改）；否则必须是 http/https 地址、有主机名、
/// 不含用户名密码、无空白或控制字符、最长 1024。允许查询参数（企业微信 / 钉钉 / 飞书的
/// 机器人地址都带 key / access_token / hook id）。
pub fn validate_webhook_url(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > MAX_WEBHOOK_URL_LEN {
        return Err(format!(
            "Webhook 地址过长（最多 {MAX_WEBHOOK_URL_LEN} 个字符）"
        ));
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("Webhook 地址不能包含空白或控制字符".into());
    }
    let parsed = reqwest::Url::parse(value).map_err(|_| "Webhook 地址格式不合法".to_string())?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Webhook 地址只支持 http/https（当前 {other}）")),
    }
    if parsed.host_str().map(str::is_empty).unwrap_or(true) {
        return Err("Webhook 地址缺少主机名".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Webhook 地址不能包含用户名或密码".into());
    }
    Ok(value.to_string())
}

/// 校验事件日志保留天数：1..=3650。
pub fn validate_events_retention_days(days: i64) -> Result<i64, String> {
    if !(MIN_EVENTS_RETENTION_DAYS..=MAX_EVENTS_RETENTION_DAYS).contains(&days) {
        return Err(format!(
            "事件保留天数应在 {MIN_EVENTS_RETENTION_DAYS}..={MAX_EVENTS_RETENTION_DAYS} 之间"
        ));
    }
    Ok(days)
}

/// 校验并规范化 frpc 版本选择：只接受 `x.y.z`（`normalize_version` 规则）。
pub fn validate_frpc_version_selection(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("frpc 版本不能为空".into());
    }
    crate::frpc_versions::normalize_version(value)
}

/// 校验 frpc 的 `user`：允许为空；否则只允许字母、数字、`_`、`-`、`.`，最长 64。
pub fn validate_frpc_user(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 64 {
        return Err("用户名过长（最多 64 个字符）".into());
    }
    if !value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err("用户名只能包含字母、数字、下划线、连字符和点".into());
    }
    Ok(value.to_string())
}

pub fn validate_transport_protocol(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    if TRANSPORT_PROTOCOLS.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!(
            "传输协议只能是 {} 之一",
            TRANSPORT_PROTOCOLS.join(" / ")
        ))
    }
}

pub fn validate_transport_pool_count(value: i64) -> Result<i64, String> {
    if (0..=1000).contains(&value) {
        Ok(value)
    } else {
        Err("连接池大小应在 0..=1000 之间".into())
    }
}

pub fn validate_heartbeat_interval(value: i64) -> Result<i64, String> {
    if value == -1 || (1..=3600).contains(&value) {
        Ok(value)
    } else {
        Err("心跳间隔应为 -1（禁用）或 1..=3600 秒".into())
    }
}

pub fn validate_heartbeat_timeout(value: i64) -> Result<i64, String> {
    if (1..=3600).contains(&value) {
        Ok(value)
    } else {
        Err("心跳超时应在 1..=3600 秒之间".into())
    }
}

pub fn validate_log_level(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    if LOG_LEVELS.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!("日志级别只能是 {} 之一", LOG_LEVELS.join(" / ")))
    }
}

/// 校验 `log.to`：允许为空（stdout）；否则为非空、无控制字符、最长 512 的路径。
pub fn validate_log_to(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 512 {
        return Err("日志文件路径过长（最多 512 个字符）".into());
    }
    if value.chars().any(|ch| ch.is_control()) {
        return Err("日志文件路径不能包含换行或控制字符".into());
    }
    Ok(value.to_string())
}

/// 校验 `log.maxDays`：1..=365。
pub fn validate_log_max_days(value: i64) -> Result<i64, String> {
    if (1..=365).contains(&value) {
        Ok(value)
    } else {
        Err("日志保留天数应在 1..=365 之间".into())
    }
}

/// 从 settings 里读取保存过的版本源列表（JSON 数组）；缺失或非法返回 `None`（调用方回落默认源）。
fn stored_source_list(raw: Option<String>) -> Option<Vec<String>> {
    let raw = raw?;
    let parsed: Vec<String> = serde_json::from_str(&raw).ok()?;
    let list = validate_source_list("版本源", &parsed).ok()?;
    (!list.is_empty()).then_some(list)
}

/// 校验单个版本源地址：只接受带主机名的 http/https 前缀地址，不允许查询参数、锚点或用户信息；
/// 返回去掉首尾空白与末尾 `/` 的规范形式。
pub fn validate_source_url(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("地址不能为空".into());
    }
    if value.len() > MAX_SOURCE_URL_LEN {
        return Err(format!("地址过长（最多 {MAX_SOURCE_URL_LEN} 个字符）"));
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("地址不能包含空白或控制字符".into());
    }
    let parsed = reqwest::Url::parse(value).map_err(|err| format!("URL 不合法：{err}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("只支持 http/https 地址（当前 {other}）")),
    }
    if parsed.host_str().map(str::is_empty).unwrap_or(true) {
        return Err("缺少主机名".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("地址不能包含用户名或密码".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("地址不能包含查询参数（?）或锚点（#）".into());
    }
    Ok(value.trim_end_matches('/').to_string())
}

/// 校验一组版本源（下载源 / 版本列表源）：逐项校验并保持顺序去重；允许为空（表示使用默认源）。
pub fn validate_source_list(label: &str, input: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input {
        let url =
            validate_source_url(raw).map_err(|err| format!("{label}「{}」：{err}", raw.trim()))?;
        if !out.contains(&url) {
            out.push(url);
        }
    }
    if out.len() > MAX_VERSION_SOURCES {
        return Err(format!("{label}最多配置 {MAX_VERSION_SOURCES} 个"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_settings() -> Settings {
        Settings {
            frps_server_addr: "frps.example.com".into(),
            frps_server_port: 7000,
            frps_auth_token: "super-secret-token".into(),
            frps_login_fail_exit: false,
            acme_email: String::new(),
            acme_staging: false,
            renew_days_before: 30,
            frpc_version: "0.68.0".into(),
            frpc_user: String::new(),
            frpc_transport: TransportSettings::default(),
            frpc_log_level: "info".into(),
            frpc_log_to: String::new(),
            frpc_log_max_days: DEFAULT_LOG_MAX_DAYS,
            frpc_log_disable_print_color: false,
            frpc_admin_port: 17401,
            frpc_admin_password: "derived-admin-password".into(),
            frpc_download_bases: vec!["https://github.com/fatedier/frp/releases/download".into()],
            frpc_releases_apis: vec!["https://api.github.com/repos/fatedier/frp/releases".into()],
            ali_key: Some("ali-key-secret-value".into()),
            ali_secret: Some("ali-secret-value".into()),
            tencent_secret_id: None,
            tencent_secret_key: None,
            check_interval_secs: DEFAULT_CHECK_INTERVAL_SECS,
            notify_webhook_url: "https://oapi.dingtalk.com/robot/send?access_token=webhook-secret"
                .into(),
            events_retention_days: DEFAULT_EVENTS_RETENTION_DAYS,
            nginx_enabled: false,
            nginx_http_port: DEFAULT_NGINX_HTTP_PORT,
            nginx_version: String::new(),
            nginx_download_bases: vec![
                crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string(),
            ],
        }
    }

    #[test]
    fn debug_output_redacts_token() {
        let text = format!("{:?}", default_settings());
        assert!(!text.contains("super-secret-token"), "{text}");
        assert!(!text.contains("derived-admin-password"), "{text}");
        assert!(!text.contains("ali-key-secret-value"), "{text}");
        assert!(!text.contains("ali-secret-value"), "{text}");
        assert!(!text.contains("webhook-secret"), "{text}");
        assert!(text.contains("<redacted>"));
        assert!(text.contains("frps.example.com"));
    }

    #[test]
    fn webhook_url_and_retention_days_are_validated() {
        assert_eq!(validate_webhook_url("").unwrap(), "");
        assert_eq!(
            validate_webhook_url(" https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abc ")
                .unwrap(),
            "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abc"
        );
        for bad in [
            "not a url",
            "hooks.example.com/x",
            "ftp://hooks.example.com/x",
            "file:///etc/passwd",
            "https://user:pass@hooks.example.com/x",
            "https://",
            "https://hooks.example.com/a b",
        ] {
            assert!(validate_webhook_url(bad).is_err(), "应拒绝 {bad:?}");
        }
        assert!(
            validate_webhook_url(&format!("https://example.com/{}", "a".repeat(1100))).is_err()
        );

        assert_eq!(validate_events_retention_days(1).unwrap(), 1);
        assert_eq!(validate_events_retention_days(3650).unwrap(), 3650);
        assert!(validate_events_retention_days(0).is_err());
        assert!(validate_events_retention_days(-1).is_err());
        assert!(validate_events_retention_days(3651).is_err());
    }

    #[test]
    fn admin_password_is_derived_and_stable() {
        let first = derive_frpc_admin_password("0123456789abcdef0123456789abcdef");
        let again = derive_frpc_admin_password("0123456789abcdef0123456789abcdef");
        let other = derive_frpc_admin_password("fedcba9876543210fedcba9876543210");
        assert_eq!(first, again);
        assert_ne!(first, other);
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert!(!first.contains("0123456789abcdef"));
        let mut settings = default_settings();
        settings.frpc_admin_port = 0;
        assert_eq!(
            settings.frpc_admin_port_or_default(),
            DEFAULT_FRPC_ADMIN_PORT
        );
    }

    #[test]
    fn check_interval_and_credentials_are_validated() {
        assert_eq!(validate_check_interval(60).unwrap(), 60);
        assert_eq!(
            validate_check_interval(MAX_CHECK_INTERVAL_SECS).unwrap(),
            7 * 86400
        );
        assert!(validate_check_interval(59).is_err());
        assert!(validate_check_interval(0).is_err());
        assert!(validate_check_interval(MAX_CHECK_INTERVAL_SECS + 1).is_err());

        assert_eq!(validate_credential("  ", "AK").unwrap(), "");
        assert_eq!(validate_credential(" abc123 ", "AK").unwrap(), "abc123");
        assert!(validate_credential("bad value", "AK").is_err());
        assert!(validate_credential("bad\nvalue", "AK").is_err());
        assert!(validate_credential(&"a".repeat(257), "AK").is_err());
    }

    #[test]
    fn cloud_credentials_come_only_from_settings() {
        let config = Config::from_lookup(|key| match key {
            "ADMIN_PASSWORD" => Some("pw".to_string()),
            "SESSION_SECRET" => Some("0123456789abcdef0123456789abcdef".to_string()),
            _ => None,
        })
        .unwrap();
        let mut settings = default_settings();
        settings.ali_key = None;
        settings.ali_secret = None;
        settings.tencent_secret_id = None;
        settings.tencent_secret_key = None;

        // 未在系统设置写过：未配置（不再有环境变量兜底）
        let creds = settings.effective_cloud();
        assert!(creds.aliyun.is_none());
        assert!(creds.tencent.is_none());
        let view = settings.view(&config);
        assert_eq!(view.env.ali_source, "none");
        assert_eq!(view.env.tencent_source, "none");
        assert!(!view.env.ali_key_set);
        assert!(!view.env.tencent_secret_id_set);

        // 写入系统设置：生效
        settings.ali_key = Some("db-key".into());
        settings.ali_secret = Some("db-secret".into());
        let creds = settings.effective_cloud();
        assert_eq!(creds.aliyun, Some(("db-key".into(), "db-secret".into())));
        assert_eq!(creds.dns_providers(), vec!["aliyun"]);
        let view = settings.view(&config);
        assert_eq!(view.env.ali_source, "settings");
        assert!(view.env.ali_key_set);
        assert!(view.env.cert_provider_ready);
        assert_eq!(view.env.dns_providers, vec!["aliyun"]);

        // 明确清除（Some("")）：停用
        settings.ali_key = Some(String::new());
        settings.ali_secret = Some(String::new());
        let creds = settings.effective_cloud();
        assert!(creds.aliyun.is_none());
        let view = settings.view(&config);
        assert_eq!(view.env.ali_source, "settings");
        assert!(!view.env.ali_key_set);
        assert!(!view.env.cert_provider_ready);
        assert!(view.env.dns_providers.is_empty());
        let text = format!("{creds:?}");
        assert!(
            !text.contains("db-key") && !text.contains("db-secret"),
            "{text}"
        );
    }

    #[test]
    fn server_addr_accepts_host_and_ip_forms() {
        assert_eq!(validate_server_addr("").unwrap(), "");
        assert_eq!(
            validate_server_addr(" frps.example.com ").unwrap(),
            "frps.example.com"
        );
        assert_eq!(validate_server_addr("1.2.3.4").unwrap(), "1.2.3.4");
        assert_eq!(validate_server_addr("2001:db8::1").unwrap(), "2001:db8::1");
        assert_eq!(
            validate_server_addr("[2001:db8::1]").unwrap(),
            "[2001:db8::1]"
        );
        for bad in [
            "https://frps.example.com",
            "frps.example.com:7000",
            "frps.example.com/path",
            "frps example.com",
        ] {
            assert!(validate_server_addr(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn email_allows_empty_and_rejects_bad_shapes() {
        assert_eq!(validate_email("").unwrap(), "");
        assert_eq!(
            validate_email(" ops@example.com ").unwrap(),
            "ops@example.com"
        );
        for bad in [
            "ops",
            "ops@",
            "@example.com",
            "ops@example",
            "a b@example.com",
            "a@@b.com",
        ] {
            assert!(validate_email(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn port_and_renew_days_ranges() {
        assert!(validate_port(0).is_err());
        assert_eq!(validate_port(7000).unwrap(), 7000);
        assert!(validate_renew_days(0).is_err());
        assert!(validate_renew_days(366).is_err());
        assert_eq!(validate_renew_days(30).unwrap(), 30);
    }

    #[test]
    fn frpc_version_selection_accepts_only_semver() {
        assert_eq!(
            validate_frpc_version_selection("v0.68.0").unwrap(),
            "0.68.0"
        );
        assert_eq!(
            validate_frpc_version_selection(" 0.61.2 ").unwrap(),
            "0.61.2"
        );
        for bad in [
            "", "env", "ENV", "../x", "0.68", "latest", "0.68.0/x", "a.b.c",
        ] {
            assert!(
                validate_frpc_version_selection(bad).is_err(),
                "应拒绝 {bad:?}"
            );
        }
    }

    #[test]
    fn frpc_user_and_transport_values_are_validated() {
        assert_eq!(validate_frpc_user("").unwrap(), "");
        assert_eq!(validate_frpc_user(" team-a_1 ").unwrap(), "team-a_1");
        for bad in ["has space", "bad/name", "中文"] {
            assert!(validate_frpc_user(bad).is_err(), "应拒绝 {bad:?}");
        }
        assert_eq!(validate_transport_protocol(" QUIC ").unwrap(), "quic");
        assert!(validate_transport_protocol("ftp").is_err());
        assert_eq!(validate_transport_pool_count(0).unwrap(), 0);
        assert_eq!(validate_transport_pool_count(1000).unwrap(), 1000);
        assert!(validate_transport_pool_count(-1).is_err());
        assert!(validate_transport_pool_count(1001).is_err());
        assert_eq!(validate_heartbeat_interval(-1).unwrap(), -1);
        assert_eq!(validate_heartbeat_interval(30).unwrap(), 30);
        assert!(validate_heartbeat_interval(0).is_err());
        assert!(validate_heartbeat_interval(-2).is_err());
        assert!(validate_heartbeat_interval(3601).is_err());
        assert_eq!(validate_heartbeat_timeout(90).unwrap(), 90);
        assert!(validate_heartbeat_timeout(0).is_err());
        assert_eq!(validate_log_level(" WARN ").unwrap(), "warn");
        assert!(validate_log_level("verbose").is_err());
        assert_eq!(validate_log_to("").unwrap(), "");
        assert_eq!(validate_log_to(" log/frpc.log ").unwrap(), "log/frpc.log");
        assert!(validate_log_to("bad\npath").is_err());
        assert!(validate_log_to(&"a".repeat(513)).is_err());
        assert_eq!(validate_log_max_days(3).unwrap(), 3);
        assert!(validate_log_max_days(0).is_err());
        assert!(validate_log_max_days(366).is_err());
    }

    #[test]
    fn version_sources_are_validated_deduped_and_ordered() {
        assert_eq!(
            validate_source_url(" https://github.com/fatedier/frp/releases/download/ ").unwrap(),
            "https://github.com/fatedier/frp/releases/download"
        );
        assert_eq!(
            validate_source_url("http://127.0.0.1:8077").unwrap(),
            "http://127.0.0.1:8077"
        );
        for bad in [
            "",
            "   ",
            "github.com/fatedier/frp/releases/download",
            "ftp://example.com/frp",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://example.com/a b",
            "https://example.com/a?x=1",
            "https://example.com/a#frag",
            "https://user:pass@example.com/a",
            "https://",
        ] {
            assert!(validate_source_url(bad).is_err(), "应拒绝 {bad:?}");
        }
        assert!(validate_source_url(&format!("https://example.com/{}", "a".repeat(600))).is_err());

        let list = validate_source_list(
            "下载源",
            &[
                "https://a.example/x/".to_string(),
                " https://a.example/x ".to_string(),
                "http://b.example/y".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(list, vec!["https://a.example/x", "http://b.example/y"]);
        assert!(validate_source_list("下载源", &[]).unwrap().is_empty());

        let too_many: Vec<String> = (0..=MAX_VERSION_SOURCES)
            .map(|i| format!("https://s{i}.example.com"))
            .collect();
        let err = validate_source_list("下载源", &too_many).unwrap_err();
        assert!(err.contains("最多配置 8 个"), "{err}");

        let err =
            validate_source_list("版本列表源", &["ftp://bad.example".to_string()]).unwrap_err();
        assert!(err.contains("版本列表源「ftp://bad.example」"), "{err}");
    }

    #[test]
    fn nginx_http_port_is_validated() {
        assert_eq!(validate_nginx_http_port(18080).unwrap(), 18080);
        assert_eq!(validate_nginx_http_port(1024).unwrap(), 1024);
        assert_eq!(validate_nginx_http_port(65535).unwrap(), 65535);
        for bad in [0u16, 80, 443, 1023] {
            assert!(validate_nginx_http_port(bad).is_err(), "应拒绝 {bad}");
        }
        assert_eq!(DEFAULT_NGINX_HTTP_PORT, 18080);
    }
}

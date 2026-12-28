//! `frpc.toml` 反向解析：把弹窗里编辑过的配置文本解析回界面设置。
//!
//! 只解析客户端通用配置（serverAddr / serverPort / loginFailExit / user / auth / transport / log）；
//! `webServer` 由 FrpCert 自动生成（127.0.0.1 admin API，供热重载），解析时忽略、保存后重新渲染；
//! `[[proxies]]` 中名称形如 `web-<数字>` 的是「域名管理」生成的受管代理（改动不会保留，只提示），
//! 其余 `[[proxies]]` 块由调用方同步为「自定义代理」保存。
//!
//! `auth.token` 保持 `<redacted>` 或留空表示「不修改现有 token」；只有写入新的明文 token 才会更新设置。
//! 解析结果与错误消息都不会回显任何 token 明文。

use toml::{Table, Value};

use crate::custom_proxies::{self, ParsedProxyBlock};
use crate::domains::DomainRow;
use crate::settings::{self, Settings};

/// `frpc.toml` 文本体积上限（防止异常大请求）。
pub const MAX_CONFIG_BYTES: usize = 256 * 1024;

const TOP_LEVEL_KEYS: &[&str] = &[
    "serverAddr",
    "serverPort",
    "loginFailExit",
    "user",
    "auth",
    // FrpCert 自动生成（127.0.0.1 上的 admin API，供 `frpc reload` 热重载）；解析时忽略，保存后按当前设置重新渲染。
    "webServer",
    "transport",
    "log",
    "proxies",
];
const AUTH_KEYS: &[&str] = &["method", "token"];
const TRANSPORT_KEYS: &[&str] = &[
    "protocol",
    "poolCount",
    "tcpMux",
    "heartbeatInterval",
    "heartbeatTimeout",
    "tls",
];
const TLS_KEYS: &[&str] = &["enable"];
const LOG_KEYS: &[&str] = &["level", "to", "maxDays", "disablePrintColor"];

/// `auth.token` 在编辑后的配置里的形态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenField {
    /// 配置里没有 `auth.token`。
    Absent,
    /// 值为空或 `<redacted>`：保留已保存的 token。
    Placeholder,
    /// 填写了新的 token 明文。
    Value(String),
}

/// 解析后的完整客户端通用配置。
pub struct ParsedFrpcConfig {
    pub server_addr: String,
    pub server_port: u16,
    pub login_fail_exit: bool,
    pub frpc_user: String,
    pub transport_protocol: String,
    pub transport_pool_count: i64,
    pub transport_tcp_mux: bool,
    pub transport_heartbeat_interval: i64,
    pub transport_heartbeat_timeout: i64,
    pub transport_tls_enable: bool,
    pub log_level: String,
    pub log_to: String,
    pub log_max_days: i64,
    pub log_disable_print_color: bool,
    pub token: TokenField,
    /// 配置里所有 `[[proxies]]` 块（受管 `web-<id>` + 自定义）。
    pub proxies: Vec<ParsedProxyBlock>,
    pub warnings: Vec<String>,
}

impl ParsedFrpcConfig {
    /// 把解析结果合并进现有设置；返回 `(新设置, 变更的键列表, token 是否更新)`。
    pub fn apply_to(&self, current: &Settings) -> (Settings, Vec<&'static str>, bool) {
        let mut next = current.clone();
        let mut changed: Vec<&'static str> = Vec::new();

        if next.frps_server_addr != self.server_addr {
            next.frps_server_addr = self.server_addr.clone();
            changed.push(settings::KEY_FRPS_SERVER_ADDR);
        }
        if next.frps_server_port != self.server_port {
            next.frps_server_port = self.server_port;
            changed.push(settings::KEY_FRPS_SERVER_PORT);
        }
        if next.frps_login_fail_exit != self.login_fail_exit {
            next.frps_login_fail_exit = self.login_fail_exit;
            changed.push(settings::KEY_FRPS_LOGIN_FAIL_EXIT);
        }
        let mut token_updated = false;
        if let TokenField::Value(token) = &self.token
            && token != &next.frps_auth_token
        {
            next.frps_auth_token = token.clone();
            changed.push(settings::KEY_FRPS_AUTH_TOKEN);
            token_updated = true;
        }
        if next.frpc_user != self.frpc_user {
            next.frpc_user = self.frpc_user.clone();
            changed.push(settings::KEY_FRPC_USER);
        }
        if next.frpc_transport.protocol != self.transport_protocol {
            next.frpc_transport.protocol = self.transport_protocol.clone();
            changed.push(settings::KEY_FRPC_TRANSPORT_PROTOCOL);
        }
        if next.frpc_transport.pool_count != self.transport_pool_count {
            next.frpc_transport.pool_count = self.transport_pool_count;
            changed.push(settings::KEY_FRPC_TRANSPORT_POOL_COUNT);
        }
        if next.frpc_transport.tcp_mux != self.transport_tcp_mux {
            next.frpc_transport.tcp_mux = self.transport_tcp_mux;
            changed.push(settings::KEY_FRPC_TRANSPORT_TCP_MUX);
        }
        if next.frpc_transport.heartbeat_interval != self.transport_heartbeat_interval {
            next.frpc_transport.heartbeat_interval = self.transport_heartbeat_interval;
            changed.push(settings::KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL);
        }
        if next.frpc_transport.heartbeat_timeout != self.transport_heartbeat_timeout {
            next.frpc_transport.heartbeat_timeout = self.transport_heartbeat_timeout;
            changed.push(settings::KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT);
        }
        if next.frpc_transport.tls_enable != self.transport_tls_enable {
            next.frpc_transport.tls_enable = self.transport_tls_enable;
            changed.push(settings::KEY_FRPC_TRANSPORT_TLS_ENABLE);
        }
        if next.frpc_log_level != self.log_level {
            next.frpc_log_level = self.log_level.clone();
            changed.push(settings::KEY_FRPC_LOG_LEVEL);
        }
        if next.frpc_log_to != self.log_to {
            next.frpc_log_to = self.log_to.clone();
            changed.push(settings::KEY_FRPC_LOG_TO);
        }
        if next.frpc_log_max_days != self.log_max_days {
            next.frpc_log_max_days = self.log_max_days;
            changed.push(settings::KEY_FRPC_LOG_MAX_DAYS);
        }
        if next.frpc_log_disable_print_color != self.log_disable_print_color {
            next.frpc_log_disable_print_color = self.log_disable_print_color;
            changed.push(settings::KEY_FRPC_LOG_DISABLE_PRINT_COLOR);
        }

        (next, changed, token_updated)
    }

    /// 配置里的**受管**代理（`web-<数字>` 或域名自定义名称）与域名管理生成的不一致时给出提示；一致返回 `None`。
    /// 自定义代理不参与比较（它们会被同步为自定义代理保存）。
    pub fn managed_proxy_warning(
        &self,
        expected: &[Table],
        domain_proxy_names: &std::collections::HashSet<String>,
    ) -> Option<String> {
        let actual: Vec<Table> = self
            .proxies
            .iter()
            .filter(|proxy| custom_proxies::is_managed_proxy(&proxy.name, domain_proxy_names))
            .map(|proxy| proxy.value.clone())
            .collect();
        if managed_signature(&actual) == managed_signature(expected) {
            return None;
        }
        Some(format!(
            "配置文件中的受管 [[proxies]]（web-<域名ID> 或域名自定义的代理名称）与「域名管理」生成的 {} 个代理不一致；受管代理由域名管理维护，保存后会重新生成，受管代理段的修改不会保留",
            expected.len()
        ))
    }

    /// 非受管代理块（将同步为自定义代理）。
    pub fn custom_proxy_blocks(
        &self,
        domain_proxy_names: &std::collections::HashSet<String>,
    ) -> Vec<ParsedProxyBlock> {
        self.proxies
            .iter()
            .filter(|proxy| !custom_proxies::is_managed_proxy(&proxy.name, domain_proxy_names))
            .cloned()
            .collect()
    }
}

fn managed_signature(tables: &[Table]) -> Vec<(String, Table)> {
    let mut signature: Vec<(String, Table)> = tables
        .iter()
        .map(|table| {
            let name = table
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            (name, table.clone())
        })
        .collect();
    signature.sort_by(|left, right| left.0.cmp(&right.0));
    signature
}

fn string_field(table: &Table, key: &str, label: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("{label} 应为字符串")),
    }
}

fn string_or(table: &Table, key: &str, label: &str, default: &str) -> Result<String, String> {
    Ok(string_field(table, key, label)?.unwrap_or_else(|| default.to_string()))
}

fn bool_field(table: &Table, key: &str, label: &str) -> Result<Option<bool>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Boolean(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("{label} 应为布尔值（true / false）")),
    }
}

fn int_field(table: &Table, key: &str, label: &str) -> Result<Option<i64>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Integer(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("{label} 应为整数")),
    }
}

fn table_field<'a>(
    parent: &'a Table,
    key: &str,
    label: &str,
    empty: &'a Table,
) -> Result<&'a Table, String> {
    match parent.get(key) {
        None => Ok(empty),
        Some(Value::Table(table)) => Ok(table),
        Some(_) => Err(format!("{label} 应为表（例如 {key}.xxx = ...）")),
    }
}

fn reject_unknown_keys(table: &Table, allowed: &[&str], prefix: &str) -> Result<(), String> {
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            let full = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            return Err(format!("暂不支持的配置项「{full}」"));
        }
    }
    Ok(())
}

/// 解析 `frpc.toml` 文本；语法错误、类型不符、未知字段或非法取值都会返回中文错误。
pub fn parse_config_text(content: &str) -> Result<ParsedFrpcConfig, String> {
    if content.len() > MAX_CONFIG_BYTES {
        return Err(format!(
            "配置内容过大（{} 字节，上限 {MAX_CONFIG_BYTES} 字节）",
            content.len()
        ));
    }
    let root: Table = toml::from_str(content).map_err(|err| format!("TOML 语法错误：{err}"))?;
    if let Some(key) = root
        .keys()
        .find(|key| !TOP_LEVEL_KEYS.contains(&key.as_str()))
    {
        return Err(format!(
            "暂不支持的配置项「{key}」；本页面可管理 serverAddr、serverPort、loginFailExit、user、auth、transport、log 与 [[proxies]]"
        ));
    }

    let server_addr_raw = string_field(&root, "serverAddr", "serverAddr")?
        .ok_or_else(|| "缺少 serverAddr（frps 服务器地址）".to_string())?;
    let server_addr = settings::validate_server_addr(&server_addr_raw)?;
    if server_addr.is_empty() {
        return Err("serverAddr 不能为空".into());
    }
    let server_port = match int_field(&root, "serverPort", "serverPort")? {
        None => settings::DEFAULT_FRPS_PORT,
        Some(value) => {
            u16::try_from(value).map_err(|_| "serverPort 应在 1..=65535 之间".to_string())?
        }
    };
    let server_port = settings::validate_port(server_port)?;
    let login_fail_exit = bool_field(&root, "loginFailExit", "loginFailExit")?.unwrap_or(false);
    let frpc_user = settings::validate_frpc_user(&string_or(&root, "user", "user", "")?)?;

    let empty = Table::new();
    let auth = table_field(&root, "auth", "auth", &empty)?;
    reject_unknown_keys(auth, AUTH_KEYS, "auth")?;
    if let Some(method) = string_field(auth, "method", "auth.method")?
        && method != "token"
    {
        return Err(format!(
            "仅支持 auth.method = \"token\"（当前为 \"{method}\"）"
        ));
    }
    let token = match auth.get("token") {
        None => TokenField::Absent,
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.contains("<redacted>") {
                TokenField::Placeholder
            } else {
                TokenField::Value(trimmed.to_string())
            }
        }
        Some(_) => return Err("auth.token 应为字符串".into()),
    };

    let transport = table_field(&root, "transport", "transport", &empty)?;
    reject_unknown_keys(transport, TRANSPORT_KEYS, "transport")?;
    let transport_protocol = settings::validate_transport_protocol(&string_or(
        transport,
        "protocol",
        "transport.protocol",
        settings::DEFAULT_TRANSPORT_PROTOCOL,
    )?)?;
    let transport_pool_count = settings::validate_transport_pool_count(
        int_field(transport, "poolCount", "transport.poolCount")?
            .unwrap_or(settings::DEFAULT_TRANSPORT_POOL_COUNT),
    )?;
    let transport_tcp_mux = bool_field(transport, "tcpMux", "transport.tcpMux")?
        .unwrap_or(settings::DEFAULT_TRANSPORT_TCP_MUX);
    let transport_heartbeat_interval = settings::validate_heartbeat_interval(
        int_field(
            transport,
            "heartbeatInterval",
            "transport.heartbeatInterval",
        )?
        .unwrap_or(settings::DEFAULT_HEARTBEAT_INTERVAL),
    )?;
    let transport_heartbeat_timeout = settings::validate_heartbeat_timeout(
        int_field(transport, "heartbeatTimeout", "transport.heartbeatTimeout")?
            .unwrap_or(settings::DEFAULT_HEARTBEAT_TIMEOUT),
    )?;
    let tls = table_field(transport, "tls", "transport.tls", &empty)?;
    reject_unknown_keys(tls, TLS_KEYS, "transport.tls")?;
    let transport_tls_enable = bool_field(tls, "enable", "transport.tls.enable")?
        .unwrap_or(settings::DEFAULT_TRANSPORT_TLS_ENABLE);

    let log = table_field(&root, "log", "log", &empty)?;
    reject_unknown_keys(log, LOG_KEYS, "log")?;
    let log_level = settings::validate_log_level(&string_or(
        log,
        "level",
        "log.level",
        settings::DEFAULT_LOG_LEVEL,
    )?)?;
    let log_to =
        settings::validate_log_to(&string_or(log, "to", "log.to", settings::DEFAULT_LOG_TO)?)?;
    let log_max_days = settings::validate_log_max_days(
        int_field(log, "maxDays", "log.maxDays")?.unwrap_or(settings::DEFAULT_LOG_MAX_DAYS),
    )?;
    let log_disable_print_color = bool_field(log, "disablePrintColor", "log.disablePrintColor")?
        .unwrap_or(settings::DEFAULT_LOG_DISABLE_PRINT_COLOR);

    let mut proxies = Vec::new();
    if let Some(value) = root.get("proxies") {
        let items = value
            .as_array()
            .ok_or_else(|| "proxies 应为数组（[[proxies]]）".to_string())?;
        for (index, item) in items.iter().enumerate() {
            if item.as_table().is_none() {
                return Err(format!("proxies[{index}] 应为表"));
            }
        }
        proxies = custom_proxies::parse_config_proxies(content, items, true)?;
    }

    let mut warnings = Vec::new();
    if matches!(token, TokenField::Absent) {
        warnings.push("配置中没有 auth.token，将保留已保存的认证 token".to_string());
    }

    Ok(ParsedFrpcConfig {
        server_addr,
        server_port,
        login_fail_exit,
        frpc_user,
        transport_protocol,
        transport_pool_count,
        transport_tcp_mux,
        transport_heartbeat_interval,
        transport_heartbeat_timeout,
        transport_tls_enable,
        log_level,
        log_to,
        log_max_days,
        log_disable_print_color,
        token,
        proxies,
        warnings,
    })
}

/// 用新的设置与域名渲染一份配置，解析出受管代理的表（不使用 nginx 路由）。
pub fn expected_managed_proxies(
    settings: &Settings,
    domains: &[DomainRow],
    data_dir: &std::path::Path,
) -> Vec<Table> {
    expected_managed_proxies_with_nginx(
        settings,
        domains,
        &std::collections::HashMap::new(),
        data_dir,
    )
}

/// 用新的设置与域名渲染一份配置，解析出受管代理的表（用于和配置文本里的受管代理对比；
/// 启用 nginx 站点时受管代理的 localAddr / Host 会按 nginx 路由覆盖）。
pub fn expected_managed_proxies_with_nginx(
    settings: &Settings,
    domains: &[DomainRow],
    nginx_routes: &std::collections::HashMap<String, u16>,
    data_dir: &std::path::Path,
) -> Vec<Table> {
    let rendered =
        crate::frpc::render_config_with_nginx(settings, domains, &[], nginx_routes, data_dir);
    parse_config_text(&rendered.toml)
        .map(|parsed| {
            parsed
                .proxies
                .into_iter()
                .map(|proxy| proxy.value)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use crate::settings::TransportSettings;

    fn no_names() -> std::collections::HashSet<String> {
        std::collections::HashSet::new()
    }

    fn base_settings() -> Settings {
        Settings {
            frps_server_addr: "frps.example.com".into(),
            frps_server_port: 7000,
            frps_auth_token: "existing-token".into(),
            frps_login_fail_exit: false,
            acme_email: String::new(),
            acme_staging: false,
            renew_days_before: 30,
            frpc_version: "0.68.0".into(),
            frpc_user: String::new(),
            frpc_transport: TransportSettings::default(),
            frpc_log_level: "info".into(),
            frpc_log_to: String::new(),
            frpc_log_max_days: 3,
            frpc_log_disable_print_color: false,
            frpc_admin_port: 17401,
            frpc_admin_password: "test-admin-password".into(),
            frpc_download_bases: vec!["https://github.com/fatedier/frp/releases/download".into()],
            frpc_releases_apis: vec!["https://api.github.com/repos/fatedier/frp/releases".into()],
            ali_key: None,
            ali_secret: None,
            tencent_secret_id: None,
            tencent_secret_key: None,
            check_interval_secs: crate::settings::DEFAULT_CHECK_INTERVAL_SECS,
            notify_webhook_url: String::new(),
            events_retention_days: crate::settings::DEFAULT_EVENTS_RETENTION_DAYS,
            nginx_enabled: false,
            nginx_http_port: crate::settings::DEFAULT_NGINX_HTTP_PORT,
            nginx_version: String::new(),
            nginx_download_bases: vec![
                crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string(),
            ],
        }
    }

    #[test]
    fn rendered_config_round_trips_without_changes() {
        let mut settings = base_settings();
        settings.frps_login_fail_exit = true;
        settings.frpc_user = "team-a".into();
        settings.frpc_transport = TransportSettings {
            protocol: "quic".into(),
            pool_count: 4,
            tcp_mux: false,
            heartbeat_interval: -1,
            heartbeat_timeout: 45,
            tls_enable: false,
        };
        settings.frpc_log_level = "debug".into();
        settings.frpc_log_to = "log/frpc.log".into();
        settings.frpc_log_max_days = 7;
        settings.frpc_log_disable_print_color = true;

        let rendered =
            crate::frpc::render_config(&settings, &[], &[], Path::new("/tmp/frp-cert-test"));
        let parsed = parse_config_text(&rendered.toml).unwrap();
        assert_eq!(parsed.token, TokenField::Value("existing-token".into()));
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let (next, changed, token_updated) = parsed.apply_to(&settings);
        assert!(changed.is_empty(), "不应有变更：{changed:?}");
        assert!(!token_updated);
        assert!(next.frps_login_fail_exit);
        assert_eq!(next.frpc_user, "team-a");
        assert_eq!(next.frpc_transport.protocol, "quic");
        assert_eq!(next.frpc_transport.pool_count, 4);
        assert!(!next.frpc_transport.tcp_mux);
        assert_eq!(next.frpc_transport.heartbeat_interval, -1);
        assert_eq!(next.frpc_transport.heartbeat_timeout, 45);
        assert!(!next.frpc_transport.tls_enable);
        assert_eq!(next.frpc_log_level, "debug");
        assert_eq!(next.frpc_log_to, "log/frpc.log");
        assert_eq!(next.frpc_log_max_days, 7);
        assert!(next.frpc_log_disable_print_color);
    }

    #[test]
    fn parses_full_config_and_keeps_redacted_token() {
        let content = r#"
serverAddr = "frps.example.com"
serverPort = 7001
loginFailExit = true
user = "team-a"

auth.method = "token"
auth.token = "<redacted>"

transport.protocol = "quic"
transport.poolCount = 4
transport.tcpMux = false
transport.heartbeatInterval = 15
transport.heartbeatTimeout = 45
transport.tls.enable = false

log.level = "debug"
"#;
        let parsed = parse_config_text(content).unwrap();
        assert_eq!(parsed.server_addr, "frps.example.com");
        assert_eq!(parsed.server_port, 7001);
        assert!(parsed.login_fail_exit);
        assert_eq!(parsed.frpc_user, "team-a");
        assert_eq!(parsed.transport_protocol, "quic");
        assert_eq!(parsed.transport_pool_count, 4);
        assert!(!parsed.transport_tcp_mux);
        assert_eq!(parsed.transport_heartbeat_interval, 15);
        assert_eq!(parsed.transport_heartbeat_timeout, 45);
        assert!(!parsed.transport_tls_enable);
        assert_eq!(parsed.log_level, "debug");
        assert_eq!(parsed.token, TokenField::Placeholder);
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert!(parsed.proxies.is_empty());

        // 占位符不修改已有 token
        let current = base_settings();
        let (next, changed, token_updated) = parsed.apply_to(&current);
        assert!(!token_updated);
        assert_eq!(next.frps_auth_token, "existing-token");
        assert!(!changed.contains(&settings::KEY_FRPS_AUTH_TOKEN));
        assert_eq!(
            changed,
            vec![
                settings::KEY_FRPS_SERVER_PORT,
                settings::KEY_FRPS_LOGIN_FAIL_EXIT,
                settings::KEY_FRPC_USER,
                settings::KEY_FRPC_TRANSPORT_PROTOCOL,
                settings::KEY_FRPC_TRANSPORT_POOL_COUNT,
                settings::KEY_FRPC_TRANSPORT_TCP_MUX,
                settings::KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL,
                settings::KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT,
                settings::KEY_FRPC_TRANSPORT_TLS_ENABLE,
                settings::KEY_FRPC_LOG_LEVEL,
            ]
        );
    }

    #[test]
    fn omitted_fields_fall_back_to_defaults_and_preserve_token() {
        let parsed = parse_config_text("serverAddr = \"frps.example.com\"\n").unwrap();
        assert_eq!(parsed.server_port, 7000);
        assert!(!parsed.login_fail_exit);
        assert_eq!(parsed.frpc_user, "");
        assert_eq!(parsed.transport_protocol, "tcp");
        assert_eq!(parsed.transport_pool_count, 0);
        assert!(parsed.transport_tcp_mux);
        assert_eq!(parsed.transport_heartbeat_interval, 30);
        assert_eq!(parsed.transport_heartbeat_timeout, 90);
        assert!(parsed.transport_tls_enable);
        assert_eq!(parsed.log_level, "info");
        assert_eq!(parsed.token, TokenField::Absent);
        assert_eq!(parsed.warnings.len(), 1);
        assert!(
            parsed.warnings[0].contains("没有 auth.token"),
            "{:?}",
            parsed.warnings
        );

        let current = base_settings();
        let (next, changed, token_updated) = parsed.apply_to(&current);
        assert!(changed.is_empty(), "{changed:?}");
        assert!(!token_updated);
        assert_eq!(next.frps_auth_token, "existing-token");
    }

    #[test]
    fn empty_or_placeholder_tokens_do_not_update_settings() {
        for raw in ["", "  ", "<redacted>", "prefix-<redacted>-suffix"] {
            let content = format!("serverAddr = \"frps.example.com\"\nauth.token = \"{raw}\"\n");
            let parsed = parse_config_text(&content).unwrap();
            assert_eq!(parsed.token, TokenField::Placeholder, "raw={raw:?}");
            let (next, changed, token_updated) = parsed.apply_to(&base_settings());
            assert!(changed.is_empty(), "raw={raw:?}");
            assert!(!token_updated);
            assert_eq!(next.frps_auth_token, "existing-token");
        }
    }

    #[test]
    fn plaintext_token_updates_only_when_changed() {
        let parsed = parse_config_text(
            "serverAddr = \"frps.example.com\"\nauth.token = \"new-secret-token\"\n",
        )
        .unwrap();
        assert_eq!(parsed.token, TokenField::Value("new-secret-token".into()));
        let current = base_settings();
        let (next, changed, token_updated) = parsed.apply_to(&current);
        assert!(token_updated);
        assert_eq!(changed, vec![settings::KEY_FRPS_AUTH_TOKEN]);
        assert_eq!(next.frps_auth_token, "new-secret-token");

        // 同样的 token 再次解析不应产生变更
        let again = parsed.apply_to(&next);
        assert!(again.1.is_empty(), "{:?}", again.1);
        assert!(!again.2);
    }

    #[test]
    fn proxy_warning_compares_managed_tables_regardless_of_order() {
        let content = r#"
serverAddr = "frps.example.com"

[[proxies]]
name = "web-2"
type = "https"
customDomains = ["b.example.com"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8081"
crtPath = "/data/certs/b.example.com/fullchain.pem"
keyPath = "/data/certs/b.example.com/privkey.pem"

[[proxies]]
name = "web-1"
type = "https"
customDomains = ["a.example.com"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8080"
crtPath = "/data/certs/a.example.com/fullchain.pem"
keyPath = "/data/certs/a.example.com/privkey.pem"
"#;
        let parsed = parse_config_text(content).unwrap();
        assert_eq!(parsed.proxies.len(), 2);
        let expected: Vec<Table> = parsed
            .proxies
            .iter()
            .map(|proxy| proxy.value.clone())
            .collect();
        assert!(
            parsed
                .managed_proxy_warning(&expected, &no_names())
                .is_none()
        );

        // 顺序无关
        let mut reversed = expected.clone();
        reversed.reverse();
        assert!(
            parsed
                .managed_proxy_warning(&reversed, &no_names())
                .is_none()
        );

        // 任一字段变化（例如 localAddr 或证书路径）都应提示
        let mut changed_addr = expected.clone();
        changed_addr[0]
            .get_mut("plugin")
            .and_then(Value::as_table_mut)
            .unwrap()
            .insert("localAddr".into(), Value::String("127.0.0.1:9999".into()));
        let warning = parsed
            .managed_proxy_warning(&changed_addr, &no_names())
            .unwrap();
        assert!(warning.contains("[[proxies]]"), "{warning}");
        assert!(warning.contains("2 个代理"), "{warning}");

        let mut changed_cert = expected.clone();
        changed_cert[0]
            .get_mut("plugin")
            .and_then(Value::as_table_mut)
            .unwrap()
            .insert("crtPath".into(), Value::String("/etc/other.pem".into()));
        assert!(
            parsed
                .managed_proxy_warning(&changed_cert, &no_names())
                .is_some()
        );

        let warning = parsed
            .managed_proxy_warning(&expected[..1], &no_names())
            .unwrap();
        assert!(warning.contains("1 个代理"), "{warning}");
        let warning = parsed.managed_proxy_warning(&[], &no_names()).unwrap();
        assert!(warning.contains("0 个代理"), "{warning}");
    }

    #[test]
    fn parses_log_file_fields_and_round_trips() {
        let content = r#"
serverAddr = "frps.example.com"

log.to = "log/frpc.log"
log.maxDays = 7
log.disablePrintColor = true
"#;
        let parsed = parse_config_text(content).unwrap();
        assert_eq!(parsed.log_to, "log/frpc.log");
        assert_eq!(parsed.log_max_days, 7);
        assert!(parsed.log_disable_print_color);
        let current = base_settings();
        let (next, changed, _) = parsed.apply_to(&current);
        assert_eq!(
            changed,
            vec![
                settings::KEY_FRPC_LOG_TO,
                settings::KEY_FRPC_LOG_MAX_DAYS,
                settings::KEY_FRPC_LOG_DISABLE_PRINT_COLOR,
            ]
        );
        assert_eq!(next.frpc_log_to, "log/frpc.log");
        assert_eq!(next.frpc_log_max_days, 7);
        assert!(next.frpc_log_disable_print_color);
        let rendered = crate::frpc::render_config(&next, &[], &[], Path::new("/tmp/frp-cert-test"));
        let reparsed = parse_config_text(&rendered.toml).unwrap();
        let (_, again, _) = reparsed.apply_to(&next);
        assert!(again.is_empty(), "{again:?}");
    }

    #[test]
    fn custom_proxies_do_not_trigger_managed_proxy_warning() {
        let content = r#"
serverAddr = "frps.example.com"

## 我的世界
[[proxies]]
name = "minecraft"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25565
"#;
        let parsed = parse_config_text(content).unwrap();
        let blocks = parsed.custom_proxy_blocks(&no_names());
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].name, "minecraft");
        assert!(
            blocks[0].block.starts_with("## 我的世界\n[[proxies]]"),
            "{}",
            blocks[0].block
        );
        // 没有受管代理 → 与空的期望列表一致，不提示
        assert!(parsed.managed_proxy_warning(&[], &no_names()).is_none());
        // 有受管代理期望但配置里没有 → 提示
        let mut expected = Table::new();
        expected.insert("name".into(), Value::String("web-1".into()));
        assert!(
            parsed
                .managed_proxy_warning(&[expected], &no_names())
                .is_some()
        );
    }

    #[test]
    fn custom_domain_proxy_name_is_treated_as_managed() {
        let content = r#"
serverAddr = "frps.example.com"

[[proxies]]
name = "blog"
type = "https"
customDomains = ["blog.example.com"]
localAddr = "127.0.0.1:8081"

[[proxies]]
name = "minecraft"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25565
"#;
        let parsed = parse_config_text(content).unwrap();
        let domain_names: std::collections::HashSet<String> =
            ["blog".to_string()].into_iter().collect();

        // blog 视为受管代理：只参与整表比对，不同步为自定义代理
        let blocks = parsed.custom_proxy_blocks(&domain_names);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].name, "minecraft");

        let mut expected = Table::new();
        expected.insert("name".into(), Value::String("blog".into()));
        assert!(
            parsed
                .managed_proxy_warning(&[expected], &domain_names)
                .is_some()
        );
        // 空的域名自定义名称集合下，blog 会被当成自定义代理（用于验证传入集合生效）
        assert_eq!(parsed.custom_proxy_blocks(&no_names()).len(), 2);
    }

    #[test]
    fn rejects_invalid_config_with_chinese_errors() {
        let cases: [(&str, &str); 22] = [
            ("serverAddr = ", "TOML 语法错误"),
            ("serverPort = 7000\n", "缺少 serverAddr"),
            ("", "缺少 serverAddr"),
            (
                "serverAddr = \"frps.example.com\"\nfoo = 1\n",
                "暂不支持的配置项「foo」",
            ),
            ("serverAddr = \"https://frps.example.com\"\n", "服务器地址"),
            (
                "serverAddr = \"frps.example.com\"\nserverPort = 0\n",
                "端口",
            ),
            (
                "serverAddr = \"frps.example.com\"\nserverPort = 70000\n",
                "serverPort 应在",
            ),
            (
                "serverAddr = \"frps.example.com\"\nserverPort = \"7000\"\n",
                "serverPort 应为整数",
            ),
            (
                "serverAddr = \"frps.example.com\"\nloginFailExit = \"yes\"\n",
                "loginFailExit 应为布尔值",
            ),
            (
                "serverAddr = \"frps.example.com\"\nuser = \"bad name\"\n",
                "用户名",
            ),
            (
                "serverAddr = \"frps.example.com\"\nauth.method = \"oidc\"\n",
                "仅支持 auth.method",
            ),
            (
                "serverAddr = \"frps.example.com\"\nauth.foo = 1\n",
                "暂不支持的配置项「auth.foo」",
            ),
            (
                "serverAddr = \"frps.example.com\"\nauth.token = 123\n",
                "auth.token 应为字符串",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.protocol = \"ftp\"\n",
                "传输协议",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.poolCount = -1\n",
                "连接池大小",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.heartbeatInterval = 0\n",
                "心跳间隔",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.heartbeatTimeout = 0\n",
                "心跳超时",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.tls.enable = \"true\"\n",
                "transport.tls.enable 应为布尔值",
            ),
            (
                "serverAddr = \"frps.example.com\"\ntransport.foo = 1\n",
                "暂不支持的配置项「transport.foo」",
            ),
            (
                "serverAddr = \"frps.example.com\"\nlog.level = \"verbose\"\n",
                "日志级别",
            ),
            (
                "serverAddr = \"frps.example.com\"\nproxies = \"x\"\n",
                "proxies 应为数组",
            ),
            (
                "serverAddr = \"frps.example.com\"\nproxies = [1]\n",
                "proxies[0] 应为表",
            ),
        ];
        for (content, expected) in cases {
            let err = match parse_config_text(content) {
                Ok(_) => panic!("应拒绝：{content}"),
                Err(err) => err,
            };
            assert!(err.contains(expected), "content={content:?} err={err:?}");
        }

        let too_large = "a".repeat(MAX_CONFIG_BYTES + 1);
        let err = match parse_config_text(&too_large) {
            Ok(_) => panic!("超长配置应被拒绝"),
            Err(err) => err,
        };
        assert!(err.contains("配置内容过大"), "{err}");
    }
}

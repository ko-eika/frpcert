//! 内置 nginx 管理：HTTP 站点（按域名 / 路径反代）与 TCP 端口代理（stream），
//! 负责配置渲染、`nginx -t` 校验、原子替换、进程守护与失败回滚。
//!
//! 约定：
//! - nginx 是可选的：只有系统设置 `nginx.enabled = true` 时才启动；
//! - 启用后，数据库里启用的 HTTP 站点会使对应受管域名在 `frpc.toml` 里的 `https2http`
//!   后端改指向 `127.0.0.1:<nginx.http_port>`（见 [`frpc_route_ports`]），TLS 仍由 frpc 终止；
//! - nginx 只监听本机回环的 HTTP 端口与各 TCP 代理的监听地址，不接触证书与私钥；
//! - 配置全部由结构化字段生成（不接受整段原始配置写入），路径 / 后端 / Host 头都严格校验。

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::config::Config;
use crate::db::{self, Db};
use crate::domains::{self, DomainRow};
use crate::frpc::{ApplyResult, ExitInfo};
use crate::settings::{self, Settings};

pub const NGINX_CONFIG_FILE: &str = "nginx.conf";
pub const NGINX_BACKUP_FILE: &str = "nginx.conf.bak";
pub const NGINX_TEMP_FILE: &str = "nginx.conf.tmp";
pub const NGINX_HTTP_BIND: &str = "127.0.0.1";
pub const NGINX_LISTEN_ADDRS: &[&str] = &["127.0.0.1", "0.0.0.0"];
pub const NGINX_STREAM_MODULE_CANDIDATES: &[&str] = &[
    "/usr/lib/nginx/modules/ngx_stream_module.so",
    "/usr/share/nginx/modules/ngx_stream_module.so",
    "/usr/lib64/nginx/modules/ngx_stream_module.so",
];
const MAX_ROUTES_PER_SITE: usize = 64;
const MAX_ROUTE_PATH_LEN: usize = 200;
const MAX_UPSTREAM_LEN: usize = 300;
const MAX_HOST_HEADER_LEN: usize = 253;
const MAX_STREAM_NAME_LEN: usize = 64;
const MAX_STREAM_UPSTREAM_LEN: usize = 300;
const LOG_TAIL_MAX_BYTES: u64 = 64 * 1024;

const DEFAULT_OBSERVE: Duration = Duration::from_millis(800);
const INITIAL_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const STABLE_RUN: Duration = Duration::from_secs(60);
const STOP_GRACE: Duration = Duration::from_secs(3);
const STDERR_TAIL_LINES: usize = 5;

// ── 数据模型 ─────────────────────────────────────────────────────────

fn default_true() -> bool {
    true
}

/// HTTP 站点里的一条路径路由。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NginxRoute {
    /// 路径前缀：`/` 或 `/music`（保存时已规范化，不带结尾斜杠）。
    pub path: String,
    /// 后端地址：`http://host:port` 或 `https://host:port`（不带路径/查询/账号）。
    pub upstream: String,
    /// 转发时去掉路径前缀（`/music/a` → `/a`）。
    #[serde(default)]
    pub strip_prefix: bool,
    /// 是否转发 WebSocket 升级头（默认开启）。
    #[serde(default = "default_true")]
    pub websocket: bool,
    /// 可选的 Host 头覆写（留空表示原样传递 `$host`）。
    #[serde(default)]
    pub host_header: String,
}

impl NginxRoute {
    pub fn new(path: impl Into<String>, upstream: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            upstream: upstream.into(),
            strip_prefix: false,
            websocket: true,
            host_header: String::new(),
        }
    }
}

/// 数据库里的 HTTP 站点（`routes` 为 JSON 数组）。
#[derive(Debug, Clone)]
pub struct NginxSite {
    pub id: i64,
    pub domain: String,
    pub enabled: i64,
    pub routes: Vec<NginxRoute>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, FromRow)]
struct NginxSiteRecord {
    id: i64,
    domain: String,
    enabled: i64,
    routes: String,
    created_at: String,
    updated_at: String,
}

fn site_from_record(record: NginxSiteRecord) -> NginxSite {
    let routes = serde_json::from_str::<Vec<NginxRoute>>(&record.routes).unwrap_or_else(|err| {
        warn!(%err, domain = %record.domain, "nginx 站点 routes JSON 解析失败，按空路由处理");
        Vec::new()
    });
    NginxSite {
        id: record.id,
        domain: record.domain,
        enabled: record.enabled,
        routes,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NginxSiteView {
    pub id: i64,
    pub domain: String,
    pub enabled: bool,
    pub routes: Vec<NginxRoute>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&NginxSite> for NginxSiteView {
    fn from(site: &NginxSite) -> Self {
        Self {
            id: site.id,
            domain: site.domain.clone(),
            enabled: site.enabled != 0,
            routes: site.routes.clone(),
            created_at: site.created_at.clone(),
            updated_at: site.updated_at.clone(),
        }
    }
}

/// 数据库里的 TCP 端口代理（nginx stream）。
#[derive(Debug, Clone)]
pub struct NginxStream {
    pub id: i64,
    pub name: String,
    pub enabled: i64,
    pub listen_addr: String,
    pub listen_port: i64,
    pub upstream: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, FromRow)]
struct NginxStreamRecord {
    id: i64,
    name: String,
    enabled: i64,
    listen_addr: String,
    listen_port: i64,
    upstream: String,
    created_at: String,
    updated_at: String,
}

impl From<NginxStreamRecord> for NginxStream {
    fn from(record: NginxStreamRecord) -> Self {
        Self {
            id: record.id,
            name: record.name,
            enabled: record.enabled,
            listen_addr: record.listen_addr,
            listen_port: record.listen_port,
            upstream: record.upstream,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct NginxStreamView {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub listen_addr: String,
    pub listen_port: u16,
    pub upstream: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&NginxStream> for NginxStreamView {
    fn from(stream: &NginxStream) -> Self {
        Self {
            id: stream.id,
            name: stream.name.clone(),
            enabled: stream.enabled != 0,
            listen_addr: stream.listen_addr.clone(),
            listen_port: u16::try_from(stream.listen_port).unwrap_or(0),
            upstream: stream.upstream.clone(),
            created_at: stream.created_at.clone(),
            updated_at: stream.updated_at.clone(),
        }
    }
}

// ── 数据库 CRUD ──────────────────────────────────────────────────────

pub async fn list_sites(pool: &Db) -> Result<Vec<NginxSite>, sqlx::Error> {
    let records: Vec<NginxSiteRecord> = sqlx::query_as(
        "SELECT id, domain, enabled, routes, created_at, updated_at FROM nginx_sites ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    Ok(records.into_iter().map(site_from_record).collect())
}

pub async fn get_site(pool: &Db, id: i64) -> Result<Option<NginxSite>, sqlx::Error> {
    let record: Option<NginxSiteRecord> = sqlx::query_as(
        "SELECT id, domain, enabled, routes, created_at, updated_at FROM nginx_sites WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(record.map(site_from_record))
}

pub async fn insert_site(
    pool: &Db,
    domain: &str,
    enabled: bool,
    routes: &[NginxRoute],
) -> Result<NginxSite, sqlx::Error> {
    let now = db::now_iso();
    let routes_json = serde_json::to_string(routes).unwrap_or_else(|_| "[]".to_string());
    let result = sqlx::query(
        "INSERT INTO nginx_sites (domain, enabled, routes, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(domain)
    .bind(i64::from(enabled))
    .bind(routes_json)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    let id = result.last_insert_rowid();
    Ok(NginxSite {
        id,
        domain: domain.to_string(),
        enabled: i64::from(enabled),
        routes: routes.to_vec(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub async fn update_site(
    pool: &Db,
    id: i64,
    domain: &str,
    enabled: bool,
    routes: &[NginxRoute],
) -> Result<Option<NginxSite>, sqlx::Error> {
    let now = db::now_iso();
    let routes_json = serde_json::to_string(routes).unwrap_or_else(|_| "[]".to_string());
    let result = sqlx::query(
        "UPDATE nginx_sites SET domain = ?, enabled = ?, routes = ?, updated_at = ? WHERE id = ?",
    )
    .bind(domain)
    .bind(i64::from(enabled))
    .bind(routes_json)
    .bind(&now)
    .bind(id)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Ok(None);
    }
    get_site(pool, id).await
}

pub async fn set_site_enabled(
    pool: &Db,
    id: i64,
    enabled: bool,
) -> Result<Option<NginxSite>, sqlx::Error> {
    let now = db::now_iso();
    let result = sqlx::query("UPDATE nginx_sites SET enabled = ?, updated_at = ? WHERE id = ?")
        .bind(i64::from(enabled))
        .bind(&now)
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Ok(None);
    }
    get_site(pool, id).await
}

pub async fn delete_site(pool: &Db, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM nginx_sites WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn delete_site_by_domain(pool: &Db, domain: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM nginx_sites WHERE domain = ?")
        .bind(domain)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn rename_site_domain(pool: &Db, old: &str, new: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE nginx_sites SET domain = ? WHERE domain = ?")
        .bind(new)
        .bind(old)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 把一条站点记录按原 id 写回（应用失败时回滚用）。
pub async fn restore_site(pool: &Db, site: &NginxSite) -> Result<(), sqlx::Error> {
    let routes_json = serde_json::to_string(&site.routes).unwrap_or_else(|_| "[]".to_string());
    sqlx::query(
        "INSERT OR REPLACE INTO nginx_sites (id, domain, enabled, routes, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(site.id)
    .bind(&site.domain)
    .bind(site.enabled)
    .bind(routes_json)
    .bind(&site.created_at)
    .bind(&site.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_streams(pool: &Db) -> Result<Vec<NginxStream>, sqlx::Error> {
    let records: Vec<NginxStreamRecord> = sqlx::query_as(
        "SELECT id, name, enabled, listen_addr, listen_port, upstream, created_at, updated_at \
         FROM nginx_streams ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    Ok(records.into_iter().map(NginxStream::from).collect())
}

pub async fn get_stream(pool: &Db, id: i64) -> Result<Option<NginxStream>, sqlx::Error> {
    let record: Option<NginxStreamRecord> = sqlx::query_as(
        "SELECT id, name, enabled, listen_addr, listen_port, upstream, created_at, updated_at \
         FROM nginx_streams WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(record.map(NginxStream::from))
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_stream(
    pool: &Db,
    name: &str,
    enabled: bool,
    listen_addr: &str,
    listen_port: u16,
    upstream: &str,
) -> Result<NginxStream, sqlx::Error> {
    let now = db::now_iso();
    let result = sqlx::query(
        "INSERT INTO nginx_streams (name, enabled, listen_addr, listen_port, upstream, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(name)
    .bind(i64::from(enabled))
    .bind(listen_addr)
    .bind(i64::from(listen_port))
    .bind(upstream)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    let id = result.last_insert_rowid();
    Ok(NginxStream {
        id,
        name: name.to_string(),
        enabled: i64::from(enabled),
        listen_addr: listen_addr.to_string(),
        listen_port: i64::from(listen_port),
        upstream: upstream.to_string(),
        created_at: now.clone(),
        updated_at: now,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn update_stream(
    pool: &Db,
    id: i64,
    name: &str,
    enabled: bool,
    listen_addr: &str,
    listen_port: u16,
    upstream: &str,
) -> Result<Option<NginxStream>, sqlx::Error> {
    let now = db::now_iso();
    let result = sqlx::query(
        "UPDATE nginx_streams SET name = ?, enabled = ?, listen_addr = ?, listen_port = ?, upstream = ?, updated_at = ? WHERE id = ?",
    )
    .bind(name)
    .bind(i64::from(enabled))
    .bind(listen_addr)
    .bind(i64::from(listen_port))
    .bind(upstream)
    .bind(&now)
    .bind(id)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Ok(None);
    }
    get_stream(pool, id).await
}

pub async fn set_stream_enabled(
    pool: &Db,
    id: i64,
    enabled: bool,
) -> Result<Option<NginxStream>, sqlx::Error> {
    let now = db::now_iso();
    let result = sqlx::query("UPDATE nginx_streams SET enabled = ?, updated_at = ? WHERE id = ?")
        .bind(i64::from(enabled))
        .bind(&now)
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Ok(None);
    }
    get_stream(pool, id).await
}

pub async fn delete_stream(pool: &Db, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM nginx_streams WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 把一条 TCP 代理记录按原 id 写回（应用失败时回滚用）。
pub async fn restore_stream(pool: &Db, stream: &NginxStream) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR REPLACE INTO nginx_streams (id, name, enabled, listen_addr, listen_port, upstream, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(stream.id)
    .bind(&stream.name)
    .bind(stream.enabled)
    .bind(&stream.listen_addr)
    .bind(stream.listen_port)
    .bind(&stream.upstream)
    .bind(&stream.created_at)
    .bind(&stream.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

// ── 校验与规范化 ─────────────────────────────────────────────────────

/// 校验并规范化路径前缀：必须以 `/` 开头，去掉结尾斜杠（根路径保持 `/`）。
pub fn normalize_route_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空：根路径请填写 /，子路径示例 /music".into());
    }
    if !trimmed.starts_with('/') {
        return Err(format!("路径「{raw}」必须以 / 开头，例如 / 或 /music"));
    }
    if trimmed.chars().count() > MAX_ROUTE_PATH_LEN {
        return Err(format!("路径过长（最多 {MAX_ROUTE_PATH_LEN} 个字符）"));
    }
    for ch in trimmed.chars() {
        let allowed = ch.is_ascii_alphanumeric()
            || matches!(ch, '/' | '-' | '_' | '.' | '~' | '@' | '%' | '+');
        if !allowed {
            return Err(format!(
                "路径「{raw}」含有不支持的字符「{ch}」：仅支持字母、数字与 / - _ . ~ @ % +"
            ));
        }
    }
    if trimmed == "/" {
        return Ok("/".into());
    }
    let normalized = trimmed.trim_end_matches('/');
    if normalized.is_empty() {
        return Ok("/".into());
    }
    Ok(normalized.to_string())
}

/// 解析 `host[:port]`（支持 `[IPv6]`），返回 (规范化主机, 可选端口)。
fn parse_host_port(
    raw: &str,
    what: &str,
    require_port: bool,
) -> Result<(String, Option<u16>), String> {
    if raw.is_empty() {
        return Err(format!("{what}不能为空"));
    }
    let (host, port_text) = if let Some(stripped) = raw.strip_prefix('[') {
        let Some((host, tail)) = stripped.split_once(']') else {
            return Err(format!("{what}的 IPv6 地址缺少右括号 ]：{raw}"));
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(format!("{what}不是合法的 IPv6 地址：{raw}"));
        }
        let port = match tail {
            "" => None,
            _ => {
                let Some(port) = tail.strip_prefix(':') else {
                    return Err(format!("{what}格式不合法：{raw}"));
                };
                Some(port)
            }
        };
        (format!("[{host}]"), port)
    } else {
        if let Some((host, port)) = raw.rsplit_once(':') {
            if host.contains(':') {
                return Err(format!("{what}的 IPv6 地址需要用方括号包裹：{raw}"));
            }
            (host.to_string(), Some(port))
        } else {
            (raw.to_string(), None)
        }
    };
    if host.is_empty() || host == "[]" {
        return Err(format!("{what}缺少主机名或 IP：{raw}"));
    }
    let host = if host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok() {
        host
    } else if domains::is_valid_hostname(&host) {
        host.to_ascii_lowercase()
    } else {
        return Err(format!("{what}的主机名不合法：{raw}"));
    };
    let port = match port_text {
        Some(text) => {
            if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
                return Err(format!("{what}的端口不合法：{raw}"));
            }
            let port = text
                .parse::<u16>()
                .map_err(|_| format!("{what}的端口超出范围（1–65535）：{raw}"))?;
            if port == 0 {
                return Err(format!("{what}的端口必须在 1–65535 之间：{raw}"));
            }
            Some(port)
        }
        None => None,
    };
    if require_port && port.is_none() {
        return Err(format!("{what}需要包含端口（例如 192.168.1.5:3389）"));
    }
    Ok((host, port))
}

/// 校验并规范化 HTTP 后端地址：`http://host:port` / `https://host:port`（不带路径、查询、账号）。
pub fn normalize_http_upstream(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("后端地址不能为空，例如 http://192.168.1.20:8080".into());
    }
    if trimmed.len() > MAX_UPSTREAM_LEN {
        return Err(format!("后端地址过长（最多 {MAX_UPSTREAM_LEN} 个字符）"));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("后端地址不能包含空白或控制字符：{raw}"));
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(format!(
            "后端地址「{raw}」需要以 http:// 或 https:// 开头，例如 http://192.168.1.20:8080"
        ));
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!("后端地址只支持 http:// 或 https://：{raw}"));
    }
    // 允许用户带一个结尾斜杠（`http://host:port/`），其余路径一律拒绝。
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return Err(format!("后端地址缺少主机和端口：{raw}"));
    }
    if rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return Err(format!(
            "后端地址只填写协议、主机和端口，不要带路径、查询参数或账号：{raw}"
        ));
    }
    let (host, port) = parse_host_port(rest, "后端地址", false)?;
    let mut normalized = format!("{scheme}://{host}");
    if let Some(port) = port {
        normalized.push(':');
        normalized.push_str(&port.to_string());
    }
    Ok(normalized)
}

/// 校验并规范化 TCP 后端地址：`host:port`（必须带端口）。
pub fn normalize_stream_upstream(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("后端地址不能为空，例如 192.168.1.5:3389".into());
    }
    if trimmed.len() > MAX_STREAM_UPSTREAM_LEN {
        return Err(format!(
            "后端地址过长（最多 {MAX_STREAM_UPSTREAM_LEN} 个字符）"
        ));
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(format!(
            "TCP 后端地址应为主机:端口（不要带 http:// 或路径）：{raw}"
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '@')
    {
        return Err(format!("TCP 后端地址不能包含空白、控制字符或 @：{raw}"));
    }
    let (host, port) = parse_host_port(trimmed, "TCP 后端地址", true)?;
    Ok(format!(
        "{host}:{}",
        port.expect("require_port 已保证端口存在")
    ))
}

pub fn validate_stream_listen_addr(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if NGINX_LISTEN_ADDRS.contains(&trimmed) {
        Ok(trimmed.to_string())
    } else {
        Err("监听地址只能是 127.0.0.1（仅本机）或 0.0.0.0（本机 + 局域网）".into())
    }
}

pub fn validate_stream_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_STREAM_NAME_LEN {
        return Err(format!("名称过长（最多 {MAX_STREAM_NAME_LEN} 个字符）"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("名称不能包含控制字符".into());
    }
    Ok(trimmed.to_string())
}

fn validate_route_host_header(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > MAX_HOST_HEADER_LEN {
        return Err(format!("Host 头过长（最多 {MAX_HOST_HEADER_LEN} 个字符）"));
    }
    for ch in trimmed.chars() {
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ':' | '[' | ']')) {
            return Err(format!(
                "Host 头含有不支持的字符「{ch}」：仅支持字母、数字与 . - _ : [ ]"
            ));
        }
    }
    Ok(trimmed.to_string())
}

/// 校验并规范化一条路由。
pub fn validate_route(route: &NginxRoute) -> Result<NginxRoute, String> {
    Ok(NginxRoute {
        path: normalize_route_path(&route.path)?,
        upstream: normalize_http_upstream(&route.upstream)?,
        strip_prefix: route.strip_prefix,
        websocket: route.websocket,
        host_header: validate_route_host_header(&route.host_header)?,
    })
}

/// 校验一组路由：至少一条、数量上限、路径不能重复。
pub fn validate_routes(routes: &[NginxRoute]) -> Result<Vec<NginxRoute>, String> {
    if routes.is_empty() {
        return Err("至少需要配置一条路径路由（例如 / → http://127.0.0.1:80）".into());
    }
    if routes.len() > MAX_ROUTES_PER_SITE {
        return Err(format!("一个站点最多配置 {MAX_ROUTES_PER_SITE} 条路由"));
    }
    let mut normalized = Vec::with_capacity(routes.len());
    let mut seen: Vec<String> = Vec::new();
    for route in routes {
        let route = validate_route(route)?;
        if seen.iter().any(|path| path == &route.path) {
            return Err(format!(
                "路径 {} 重复：同一站点内每条路由的路径必须唯一",
                route.path
            ));
        }
        seen.push(route.path.clone());
        normalized.push(route);
    }
    Ok(normalized)
}

/// 校验并规范化站点（域名 + 路由）。
pub fn validate_site(
    domain: &str,
    routes: &[NginxRoute],
) -> Result<(String, Vec<NginxRoute>), String> {
    let domain = domain.trim().to_ascii_lowercase();
    if !domains::is_valid_hostname(&domain) {
        return Err(format!("域名不合法：{domain}"));
    }
    Ok((domain, validate_routes(routes)?))
}

/// 校验并规范化 TCP 端口代理。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedStream {
    pub name: String,
    pub listen_addr: String,
    pub listen_port: u16,
    pub upstream: String,
}

pub fn validate_stream(
    name: &str,
    listen_addr: &str,
    listen_port: u16,
    upstream: &str,
) -> Result<ValidatedStream, String> {
    if listen_port == 0 {
        return Err("监听端口必须在 1–65535 之间".into());
    }
    Ok(ValidatedStream {
        name: validate_stream_name(name)?,
        listen_addr: validate_stream_listen_addr(listen_addr)?,
        listen_port,
        upstream: normalize_stream_upstream(upstream)?,
    })
}

/// 同一站点域名只能有一个；返回冲突站点的 id。
pub fn find_site_domain_conflict(
    sites: &[NginxSite],
    domain: &str,
    self_id: Option<i64>,
) -> Option<i64> {
    sites
        .iter()
        .find(|site| Some(site.id) != self_id && site.domain == domain)
        .map(|site| site.id)
}

/// 启用中的 TCP 代理之间监听端口不能冲突；也不能占用 nginx HTTP 端口。
/// 0.0.0.0 与 127.0.0.1 在同一端口上互相冲突。
pub fn check_stream_conflicts(
    streams: &[NginxStream],
    candidate: &ValidatedStream,
    self_id: Option<i64>,
    http_port: u16,
) -> Result<(), String> {
    if candidate.listen_port == http_port {
        return Err(format!(
            "TCP 端口 {} 已被 Nginx HTTP 监听占用（HTTP 端口 {}），请换一个端口",
            candidate.listen_port, http_port
        ));
    }
    for stream in streams {
        if stream.enabled == 0 || Some(stream.id) == self_id {
            continue;
        }
        let addr_conflict = stream.listen_addr == candidate.listen_addr
            || stream.listen_addr == "0.0.0.0"
            || candidate.listen_addr == "0.0.0.0";
        if addr_conflict && stream.listen_port == i64::from(candidate.listen_port) {
            let label = if stream.name.is_empty() {
                format!("TCP 代理 #{}", stream.id)
            } else {
                format!("TCP 代理「{}」", stream.name)
            };
            return Err(format!(
                "监听端口 {} 已被{label}占用（{}），请换一个端口",
                candidate.listen_port, stream.listen_addr
            ));
        }
    }
    Ok(())
}

/// nginx 启用时，将启用的 HTTP 站点域名映射到 nginx HTTP 监听端口（供 frpc 渲染使用）。
pub fn frpc_route_ports(settings: &Settings, sites: &[NginxSite]) -> HashMap<String, u16> {
    if !settings.nginx_enabled {
        return HashMap::new();
    }
    sites
        .iter()
        .filter(|site| site.enabled != 0)
        .map(|site| (site.domain.clone(), settings.nginx_http_port))
        .collect()
}

// ── 配置渲染 ─────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct NginxRenderOutput {
    pub conf: String,
    pub site_count: usize,
    pub route_count: usize,
    pub stream_count: usize,
    pub skipped: Vec<String>,
    pub needs_stream_module: bool,
}

fn nginx_quote_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn server_names(domain_row: &DomainRow) -> Vec<String> {
    let mut names = vec![domain_row.domain.clone()];
    for extra in domain_row
        .extra_domains
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !names.iter().any(|existing| existing == extra) {
            names.push(extra.to_string());
        }
    }
    names
}

fn render_location(out: &mut String, route: &NginxRoute) {
    let upstream = route.upstream.trim_end_matches('/');
    let websocket = if route.websocket {
        "            proxy_set_header Upgrade $http_upgrade;\n            proxy_set_header Connection $connection_upgrade;\n".to_string()
    } else {
        "            proxy_set_header Connection \"\";\n".to_string()
    };
    let host = if route.host_header.is_empty() {
        "$host".to_string()
    } else {
        route.host_header.clone()
    };
    let mut emit = |header: &str, pass_with_slash: bool| {
        out.push_str(&format!("\n        location {header} {{\n"));
        out.push_str("            proxy_http_version 1.1;\n");
        out.push_str(&format!("            proxy_set_header Host {host};\n"));
        out.push_str("            proxy_set_header X-Real-IP $remote_addr;\n");
        out.push_str("            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
        out.push_str("            proxy_set_header X-Forwarded-Proto https;\n");
        out.push_str("            proxy_set_header X-Forwarded-Host $host;\n");
        out.push_str(&websocket);
        let pass = if pass_with_slash {
            format!("{upstream}/")
        } else {
            upstream.to_string()
        };
        out.push_str(&format!("            proxy_pass {pass};\n"));
        out.push_str("            proxy_read_timeout 300s;\n");
        out.push_str("            proxy_send_timeout 300s;\n");
        if upstream.starts_with("https://") {
            out.push_str("            proxy_ssl_server_name on;\n");
            out.push_str("            proxy_ssl_verify off;\n");
        }
        out.push_str("        }\n");
    };

    if route.path == "/" {
        emit("/", false);
    } else {
        // 非根路径：同时生成「精确匹配」与「前缀匹配」两块。
        // 去前缀时 proxy_pass 带结尾 `/`，nginx 会把匹配到的 location 路径替换为 `/`；
        // 保留路径时不带 URI，原样转发。
        emit(&format!("= {}", route.path), route.strip_prefix);
        emit(&format!("{}/", route.path), route.strip_prefix);
    }
}

/// 渲染完整的 `nginx.conf`。
///
/// - 始终生成一个默认 server（未匹配 Host 返回 404），避免请求落到第一个站点；
/// - 只渲染启用的站点与 TCP 代理；关联域名不存在的站点跳过并记录在 `skipped`；
/// - 只有存在启用的 TCP 代理时才生成 `stream {}` 并加载 stream 动态模块。
pub fn render_config(
    http_port: u16,
    domains: &[DomainRow],
    sites: &[NginxSite],
    streams: &[NginxStream],
    data_dir: &Path,
    stream_module: Option<&Path>,
    stream_builtin: bool,
) -> NginxRenderOutput {
    let nginx_dir = data_dir.join("nginx");
    let logs_dir = nginx_dir.join("logs");
    let pid_path = nginx_dir.join("nginx.pid");
    let error_log = logs_dir.join("error.log");
    let access_log = logs_dir.join("access.log");
    let stream_log = logs_dir.join("stream-access.log");

    let enabled_streams: Vec<&NginxStream> = streams.iter().filter(|s| s.enabled != 0).collect();
    // stream 已静态编译进二进制（nginx.org 官方包带 --with-stream）时不需要 load_module。
    let needs_stream_module = !enabled_streams.is_empty() && !stream_builtin;

    let mut out = String::new();
    out.push_str("# 本文件由 FrpCert 自动生成（反代服务页）；请通过页面修改，不要手工编辑。\n\n");
    if needs_stream_module {
        if let Some(module) = stream_module {
            out.push_str(&format!("load_module {};\n\n", nginx_quote_path(module)));
        } else {
            out.push_str(
                "# 警告：缺少 nginx stream 动态模块（libnginx-mod-stream），以下 stream 配置无法加载。\n\n",
            );
        }
    }
    out.push_str("user root;\n");
    out.push_str("worker_processes auto;\n");
    out.push_str("daemon off;\n");
    out.push_str(&format!("pid {};\n", nginx_quote_path(&pid_path)));
    out.push_str(&format!(
        "error_log {} warn;\n\n",
        nginx_quote_path(&error_log)
    ));
    out.push_str("events {\n    worker_connections 1024;\n}\n\n");

    out.push_str("http {\n");
    out.push_str(&format!(
        "    access_log {};\n",
        nginx_quote_path(&access_log)
    ));
    out.push_str(&format!(
        "    client_body_temp_path {};\n",
        nginx_quote_path(&nginx_dir.join("tmp/client_body"))
    ));
    out.push_str(&format!(
        "    proxy_temp_path {};\n",
        nginx_quote_path(&nginx_dir.join("tmp/proxy"))
    ));
    out.push_str(&format!(
        "    fastcgi_temp_path {};\n",
        nginx_quote_path(&nginx_dir.join("tmp/fastcgi"))
    ));
    out.push_str(&format!(
        "    uwsgi_temp_path {};\n",
        nginx_quote_path(&nginx_dir.join("tmp/uwsgi"))
    ));
    out.push_str(&format!(
        "    scgi_temp_path {};\n",
        nginx_quote_path(&nginx_dir.join("tmp/scgi"))
    ));
    out.push_str("    client_max_body_size 0;\n");
    out.push_str("    proxy_read_timeout 300s;\n");
    out.push_str("    proxy_send_timeout 300s;\n");
    out.push_str("\n    map $http_upgrade $connection_upgrade {\n        default upgrade;\n        '' close;\n    }\n");
    out.push_str(&format!(
        "\n    server {{\n        listen {NGINX_HTTP_BIND}:{http_port} default_server;\n        server_name _;\n        return 404;\n    }}\n"
    ));

    let mut site_count = 0usize;
    let mut route_count = 0usize;
    let mut skipped = Vec::new();

    for site in sites {
        if site.enabled == 0 {
            continue;
        }
        let Some(domain_row) = domains.iter().find(|row| row.domain == site.domain) else {
            skipped.push(format!("站点 {} 关联的域名不存在，已跳过", site.domain));
            continue;
        };
        let routes = match validate_routes(&site.routes) {
            Ok(routes) => routes,
            Err(err) => {
                skipped.push(format!("站点 {} 配置无效（{err}），已跳过", site.domain));
                continue;
            }
        };
        let names = server_names(domain_row);
        out.push_str("\n    server {\n");
        out.push_str(&format!("        listen {NGINX_HTTP_BIND}:{http_port};\n"));
        out.push_str(&format!("        server_name {};\n", names.join(" ")));
        for route in &routes {
            render_location(&mut out, route);
        }
        out.push_str("    }\n");
        site_count += 1;
        route_count += routes.len();
    }
    out.push_str("}\n");

    if !enabled_streams.is_empty() {
        out.push_str("\nstream {\n");
        out.push_str(
            "    log_format stream_basic '$remote_addr [$time_local] $protocol $status $bytes_sent $bytes_received $session_time $upstream_addr';\n",
        );
        out.push_str(&format!(
            "    access_log {} stream_basic;\n",
            nginx_quote_path(&stream_log)
        ));
        let mut stream_count = 0usize;
        for stream in enabled_streams {
            let upstream = match normalize_stream_upstream(&stream.upstream) {
                Ok(value) => value,
                Err(err) => {
                    skipped.push(format!("TCP 代理 #{} 配置无效（{err}），已跳过", stream.id));
                    continue;
                }
            };
            let listen_addr = if NGINX_LISTEN_ADDRS.contains(&stream.listen_addr.as_str()) {
                stream.listen_addr.as_str()
            } else {
                skipped.push(format!(
                    "TCP 代理 #{} 监听地址无效（{}），已跳过",
                    stream.id, stream.listen_addr
                ));
                continue;
            };
            let Some(listen_port) = u16::try_from(stream.listen_port)
                .ok()
                .filter(|port| *port != 0)
            else {
                skipped.push(format!(
                    "TCP 代理 #{} 监听端口无效（{}），已跳过",
                    stream.id, stream.listen_port
                ));
                continue;
            };
            out.push_str("\n    server {\n");
            out.push_str(&format!("        listen {listen_addr}:{listen_port};\n"));
            out.push_str(&format!("        proxy_pass {upstream};\n"));
            out.push_str("        proxy_connect_timeout 10s;\n");
            out.push_str("        proxy_timeout 300s;\n");
            out.push_str("    }\n");
            stream_count += 1;
        }
        out.push_str("}\n");
        return NginxRenderOutput {
            conf: out,
            site_count,
            route_count,
            stream_count,
            skipped,
            needs_stream_module,
        };
    }

    NginxRenderOutput {
        conf: out,
        site_count,
        route_count,
        stream_count: 0,
        skipped,
        needs_stream_module,
    }
}

/// 在 `<DATA_DIR>/nginx/modules/` 与常见系统路径里查找 nginx stream 动态模块。
pub fn detect_stream_module(data_dir: &Path) -> Option<PathBuf> {
    let bundled = data_dir
        .join("nginx")
        .join("modules")
        .join("ngx_stream_module.so");
    if bundled.is_file() {
        return Some(bundled);
    }
    NGINX_STREAM_MODULE_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

// ── 配置预览与日志 ────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct NginxConfigView {
    pub path: String,
    pub exists: bool,
    /// 磁盘上的 nginx.conf 是否与按当前数据库生成的配置一致。
    pub applied: bool,
    pub content: String,
    pub bytes: u64,
    pub modified_at: Option<String>,
    pub backup_exists: bool,
    pub backup_modified_at: Option<String>,
    pub warnings: Vec<String>,
}

fn file_meta(path: &Path) -> Option<(String, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok()?;
    let at = chrono::DateTime::<chrono::Utc>::from(modified)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    Some((at, meta.len()))
}

pub async fn config_view(config: &Config, pool: &Db) -> Result<NginxConfigView, String> {
    let settings = Settings::load(pool, config)
        .await
        .map_err(|err| format!("读取设置失败：{err}"))?;
    let domains = domains::list(pool)
        .await
        .map_err(|err| format!("读取域名失败：{err}"))?;
    let sites = list_sites(pool)
        .await
        .map_err(|err| format!("读取 Nginx 站点失败：{err}"))?;
    let streams = list_streams(pool)
        .await
        .map_err(|err| format!("读取 TCP 代理失败：{err}"))?;
    let effective_bin = crate::nginx_versions::resolve_bin(config, &settings.nginx_version);
    let stream_builtin = binary_has_builtin_stream(&effective_bin);
    let stream_module = if stream_builtin {
        None
    } else {
        detect_stream_module(&config.data_dir)
    };
    let rendered = render_config(
        settings.nginx_http_port,
        &domains,
        &sites,
        &streams,
        &config.data_dir,
        stream_module.as_deref(),
        stream_builtin,
    );
    let mut warnings = rendered.skipped;
    if rendered.needs_stream_module && stream_module.is_none() {
        warnings.push(
            "未找到 nginx stream 动态模块（libnginx-mod-stream）；启用 TCP 端口代理前需要在镜像里安装该模块"
                .into(),
        );
    }
    let nginx_dir = config.data_dir.join("nginx");
    let path = nginx_dir.join(NGINX_CONFIG_FILE);
    let backup_path = nginx_dir.join(NGINX_BACKUP_FILE);
    let (exists, disk) = match std::fs::read_to_string(&path) {
        Ok(text) => (true, Some(text)),
        Err(_) => (false, None),
    };
    let applied = disk.as_deref() == Some(rendered.conf.as_str());
    let (modified_at, bytes) = match file_meta(&path) {
        Some((at, size)) => (Some(at), size),
        None => (None, rendered.conf.len() as u64),
    };
    let (backup_exists, backup_modified_at) = match file_meta(&backup_path) {
        Some((at, _)) => (true, Some(at)),
        None => (false, None),
    };
    Ok(NginxConfigView {
        path: path.display().to_string(),
        exists,
        applied,
        content: rendered.conf,
        bytes,
        modified_at,
        backup_exists,
        backup_modified_at,
        warnings,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct NginxLogView {
    pub kind: String,
    pub path: String,
    pub exists: bool,
    pub content: String,
    pub bytes: u64,
    pub modified_at: Option<String>,
}

/// 读取 nginx 日志尾部（仅允许 error / access / stream 三种固定文件）。
pub fn read_log_tail(config: &Config, kind: &str, lines: usize) -> Result<NginxLogView, String> {
    let file_name = match kind.trim() {
        "error" => "error.log",
        "access" => "access.log",
        "stream" => "stream-access.log",
        other => {
            return Err(format!(
                "未知日志类型「{other}」：只支持 error / access / stream"
            ));
        }
    };
    let path = config.data_dir.join("nginx").join("logs").join(file_name);
    let normalized_kind = kind.trim().to_string();
    let (modified_at, bytes) = match file_meta(&path) {
        Some((at, size)) => (Some(at), size),
        None => {
            return Ok(NginxLogView {
                kind: normalized_kind,
                path: path.display().to_string(),
                exists: false,
                content: String::new(),
                bytes: 0,
                modified_at: None,
            });
        }
    };
    let mut file = std::fs::File::open(&path).map_err(|err| format!("打开日志失败：{err}"))?;
    if bytes > LOG_TAIL_MAX_BYTES {
        file.seek(SeekFrom::Start(bytes - LOG_TAIL_MAX_BYTES))
            .map_err(|err| format!("读取日志失败：{err}"))?;
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|err| format!("读取日志失败：{err}"))?;
    let text = String::from_utf8_lossy(&buf);
    let max_lines = lines.clamp(1, 500);
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(max_lines);
    let content = all[start..].join("\n");
    Ok(NginxLogView {
        kind: normalized_kind,
        path: path.display().to_string(),
        exists: true,
        content,
        bytes,
        modified_at,
    })
}

// ── 状态与守护 ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct NginxStatus {
    pub installed: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub bin: String,
    /// 是否在系统设置 / 反代服务页面开启。
    pub enabled: bool,
    pub http_port: u16,
    /// 实际 HTTP 监听地址，例如 `127.0.0.1:18080`。
    pub http_listen: String,
    pub config_path: String,
    pub last_apply: Option<ApplyResult>,
    pub last_exit: Option<ExitInfo>,
    pub restarts: u32,
    pub message: String,
}

#[derive(Default)]
struct Snapshot {
    installed: bool,
    running: bool,
    pid: Option<u32>,
    version: Option<String>,
    bin: PathBuf,
    enabled: bool,
    http_port: u16,
    last_apply: Option<ApplyResult>,
    last_exit: Option<ExitInfo>,
    restarts: u32,
}

enum ActorCmd {
    Apply {
        reply: oneshot::Sender<Result<ApplyResult, String>>,
    },
    Restart {
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// 切换 nginx 可执行文件（系统 nginx ↔ 托管版本）：启用状态下停止旧进程并用新二进制重新应用。
    SetBin {
        bin: PathBuf,
        reply: oneshot::Sender<Result<ApplyResult, String>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// 对外句柄：`clone` 共享同一个守护 actor。
#[derive(Clone)]
pub struct NginxManager {
    tx: mpsc::Sender<ActorCmd>,
    snapshot: Arc<RwLock<Snapshot>>,
    config_path: PathBuf,
}

impl NginxManager {
    pub fn start(config: &Config, db: Db) -> Self {
        Self::start_inner(config, db, None, DEFAULT_OBSERVE)
    }

    pub fn start_with_bin(config: &Config, db: Db, bin: PathBuf) -> Self {
        Self::start_with_bin_and_observe(config, db, bin, DEFAULT_OBSERVE)
    }

    /// 测试 / 自定义路径：指定 nginx 可执行文件与「启动后观察存活」的时长。
    /// 未选择托管版本（`nginx.version` 为空）时使用这里指定的可执行文件；
    /// 选择了托管版本后使用 `<DATA_DIR>/nginx/versions/<version>/nginx`。
    pub fn start_with_bin_and_observe(
        config: &Config,
        db: Db,
        bin: PathBuf,
        observe: Duration,
    ) -> Self {
        Self::start_inner(config, db, Some(bin), observe)
    }

    fn start_inner(
        config: &Config,
        db: Db,
        override_bin: Option<PathBuf>,
        observe: Duration,
    ) -> Self {
        let bin = override_bin.clone().unwrap_or_else(default_nginx_bin);
        let installed = bin.is_file();
        let version = if installed {
            detect_version(&bin)
        } else {
            None
        };
        let (tx, rx) = mpsc::channel(8);
        let snapshot = Arc::new(RwLock::new(Snapshot {
            installed,
            running: false,
            pid: None,
            version,
            bin: bin.clone(),
            enabled: false,
            http_port: settings::DEFAULT_NGINX_HTTP_PORT,
            last_apply: None,
            last_exit: None,
            restarts: 0,
        }));
        let actor = Actor {
            config: config.clone(),
            db,
            snapshot: snapshot.clone(),
            bin,
            override_bin,
            child: None,
            started_at: None,
            last_exit: None,
            last_apply: None,
            restarts: 0,
            next_restart: None,
            backoff: INITIAL_BACKOFF,
            observe,
            stderr_tail: Arc::new(StdMutex::new(VecDeque::new())),
            enabled: false,
            http_port: settings::DEFAULT_NGINX_HTTP_PORT,
        };
        tokio::spawn(actor.run(rx));
        Self {
            tx,
            snapshot,
            config_path: config.data_dir.join("nginx").join(NGINX_CONFIG_FILE),
        }
    }

    pub fn status(&self) -> NginxStatus {
        let snap = self.snapshot.read().expect("snapshot 锁未被污染");
        let message = if !snap.enabled {
            if snap.installed {
                "未启用（已停止运行）".to_string()
            } else {
                "未启用（当前环境未检测到 nginx）".to_string()
            }
        } else if !snap.installed {
            format!(
                "未找到 nginx 可执行文件：{}（请确认镜像内已安装 nginx）",
                snap.bin.display()
            )
        } else if snap.running {
            "运行中".to_string()
        } else if let Some(apply) = &snap.last_apply
            && !apply.ok
        {
            format!("未运行（{}）", apply.message)
        } else if snap.last_exit.is_some() {
            "已退出，等待重启".to_string()
        } else {
            "尚未启动（请应用配置）".to_string()
        };
        NginxStatus {
            installed: snap.installed,
            running: snap.running,
            pid: snap.pid,
            version: snap.version.clone(),
            bin: snap.bin.display().to_string(),
            enabled: snap.enabled,
            http_port: snap.http_port,
            http_listen: format!("{NGINX_HTTP_BIND}:{}", snap.http_port),
            config_path: self.config_path.display().to_string(),
            last_apply: snap.last_apply.clone(),
            last_exit: snap.last_exit.clone(),
            restarts: snap.restarts,
            message,
        }
    }

    /// 按当前数据库配置生成 → `nginx -t` 校验 → 原子替换 → 重启并观察，失败时回滚。
    /// 未启用时只确保进程已停止，并返回成功结果。
    pub async fn apply(&self) -> Result<ApplyResult, String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorCmd::Apply { reply })
            .await
            .map_err(|_| "nginx 守护任务已退出".to_string())?;
        rx.await.map_err(|_| "nginx 守护任务已退出".to_string())?
    }

    /// 切换 nginx 可执行文件（系统 ↔ 托管版本）。启用状态下会停止旧进程并用新二进制重新应用，
    /// 因此若面板正通过内置 nginx 访问，本次响应可能被断开（调用方可据 status 确认结果）。
    pub async fn set_bin(&self, bin: PathBuf) -> Result<ApplyResult, String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorCmd::SetBin { bin, reply })
            .await
            .map_err(|_| "nginx 守护任务已退出".to_string())?;
        rx.await.map_err(|_| "nginx 守护任务已退出".to_string())?
    }

    /// 只重启 nginx 进程，不改配置。
    pub async fn restart(&self) -> Result<(), String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorCmd::Restart { reply })
            .await
            .map_err(|_| "nginx 守护任务已退出".to_string())?;
        rx.await.map_err(|_| "nginx 守护任务已退出".to_string())?
    }

    /// 优雅停止 nginx 并退出守护任务。
    pub async fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(ActorCmd::Shutdown { reply }).await.is_ok() {
            let _ = rx.await;
        }
    }
}

pub fn default_nginx_bin() -> PathBuf {
    let candidates = [
        "/usr/sbin/nginx",
        "/usr/local/sbin/nginx",
        "/usr/bin/nginx",
        "/usr/local/bin/nginx",
        "/opt/homebrew/bin/nginx",
    ];
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return path;
        }
    }
    PathBuf::from("/usr/sbin/nginx")
}

/// 同步读取 `nginx -v`（输出在 stderr），解析出 `x.y.z` 版本号。
pub fn detect_version(bin: &Path) -> Option<String> {
    let output = std::process::Command::new(bin).arg("-v").output().ok()?;
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    if let Some(index) = line.find("nginx/") {
        let version = line[index + "nginx/".len()..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim();
        if !version.is_empty() {
            return Some(version.to_string());
        }
    }
    if output.status.success() {
        Some(line.to_string())
    } else {
        None
    }
}

/// 判断某个 nginx 二进制是否已把 stream 模块静态编译进来（`nginx -V` 里有独立的
/// `--with-stream`；动态模块形式是 `--with-stream=dynamic`，需要 load_module）。
pub fn binary_has_builtin_stream(bin: &Path) -> bool {
    let Ok(output) = std::process::Command::new(bin).arg("-V").output() else {
        return false;
    };
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    text.split_whitespace()
        .any(|token| token == "--with-stream")
}

enum Event {
    Cmd(Option<ActorCmd>),
    Exited(std::io::Result<std::process::ExitStatus>),
    RestartDue,
}

struct Actor {
    config: Config,
    db: Db,
    snapshot: Arc<RwLock<Snapshot>>,
    bin: PathBuf,
    /// 构造时显式指定的可执行文件（测试用 / 第三方路径）；未选择托管版本时使用。
    override_bin: Option<PathBuf>,
    child: Option<Child>,
    started_at: Option<Instant>,
    last_exit: Option<ExitInfo>,
    last_apply: Option<ApplyResult>,
    restarts: u32,
    next_restart: Option<Instant>,
    backoff: Duration,
    observe: Duration,
    stderr_tail: Arc<StdMutex<VecDeque<String>>>,
    enabled: bool,
    http_port: u16,
}

impl Actor {
    async fn load_persisted_last_apply(&self) -> Option<ApplyResult> {
        let raw = settings::get_value(&self.db, settings::KEY_NGINX_LAST_APPLY)
            .await
            .ok()??;
        match serde_json::from_str::<ApplyResult>(&raw) {
            Ok(result) => Some(result),
            Err(err) => {
                warn!(%err, "读取持久化的 nginx 最近应用结果失败，已忽略");
                None
            }
        }
    }

    async fn refresh_settings_meta(&mut self) {
        match Settings::load(&self.db, &self.config).await {
            Ok(settings) => {
                self.enabled = settings.nginx_enabled;
                self.http_port = settings.nginx_http_port;
                let desired = self.selected_bin(&settings);
                if desired != self.bin {
                    self.set_bin_path(desired);
                }
                let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
                snap.enabled = self.enabled;
                snap.http_port = self.http_port;
            }
            Err(err) => warn!(%err, "读取设置失败，nginx 状态保持默认"),
        }
    }

    /// 按设置选择实际要执行的 nginx：`nginx.version` 非空时使用托管目录里的二进制，
    /// 为空时使用显式指定的可执行文件或系统自带 nginx。
    fn selected_bin(&self, settings: &Settings) -> PathBuf {
        if !settings.nginx_version.trim().is_empty()
            && let Ok(version) = crate::nginx_versions::normalize_version(&settings.nginx_version)
        {
            return crate::nginx_versions::managed_bin(&self.config.data_dir, &version);
        }
        self.override_bin.clone().unwrap_or_else(default_nginx_bin)
    }

    fn set_bin_path(&mut self, bin: PathBuf) {
        let installed = bin.is_file();
        let version = if installed {
            detect_version(&bin)
        } else {
            None
        };
        self.bin = bin;
        let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
        snap.bin = self.bin.clone();
        snap.installed = installed;
        snap.version = version;
    }

    async fn run(mut self, mut rx: mpsc::Receiver<ActorCmd>) {
        let mut child: Option<Child> = None;
        self.refresh_settings_meta().await;
        if let Some(result) = self.load_persisted_last_apply().await {
            self.last_apply = Some(result.clone());
            let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
            snap.last_apply = Some(result);
        }
        loop {
            let next_restart = self.next_restart;
            let event = tokio::select! {
                cmd = rx.recv() => Event::Cmd(cmd),
                status = wait_child(&mut child), if child.is_some() => Event::Exited(status),
                _ = sleep_until_opt(next_restart), if child.is_none() && next_restart.is_some() => Event::RestartDue,
            };
            match event {
                Event::Cmd(None) => {
                    self.child = child;
                    self.stop_child().await;
                    break;
                }
                Event::Cmd(Some(ActorCmd::Shutdown { reply })) => {
                    self.child = child;
                    self.stop_child().await;
                    let _ = reply.send(());
                    break;
                }
                Event::Cmd(Some(ActorCmd::Apply { reply })) => {
                    self.child = child;
                    let result = self.apply().await;
                    let _ = reply.send(result);
                    child = self.child.take();
                }
                Event::Cmd(Some(ActorCmd::Restart { reply })) => {
                    self.child = child;
                    let result = self.restart().await;
                    let _ = reply.send(result);
                    child = self.child.take();
                }
                Event::Cmd(Some(ActorCmd::SetBin { bin, reply })) => {
                    self.child = child;
                    self.refresh_settings_meta().await;
                    self.set_bin_path(bin);
                    self.stop_child().await;
                    let result = if self.enabled {
                        self.apply().await
                    } else {
                        let message = "已切换 nginx 可执行文件（内置 nginx 未启用）".to_string();
                        Ok(self.record_last_apply(true, message).await)
                    };
                    let _ = reply.send(result);
                    child = self.child.take();
                }
                Event::Exited(status) => {
                    child = None;
                    self.on_child_exit(status).await;
                }
                Event::RestartDue => {
                    match self.spawn_child().await {
                        Ok(()) => {
                            info!("nginx 已按退避计划重新启动");
                            db::log_event(
                                &self.db,
                                None,
                                "info",
                                "nginx 已自动重新启动",
                                "nginx restarted automatically",
                            )
                            .await;
                        }
                        Err(err) => {
                            warn!(%err, "自动重启 nginx 失败，停止重试");
                            self.next_restart = None;
                            let message = format!("自动重启 nginx 失败：{err}");
                            let message_en = format!("Failed to auto-restart nginx: {err}");
                            self.record_last_apply(false, message.clone()).await;
                            db::log_event(&self.db, None, "error", &message, &message_en).await;
                        }
                    }
                    child = self.child.take();
                }
            }
        }
    }

    fn nginx_dir(&self) -> PathBuf {
        self.config.data_dir.join("nginx")
    }

    fn config_path(&self) -> PathBuf {
        self.nginx_dir().join(NGINX_CONFIG_FILE)
    }

    fn backup_path(&self) -> PathBuf {
        self.nginx_dir().join(NGINX_BACKUP_FILE)
    }

    fn temp_path(&self) -> PathBuf {
        self.nginx_dir().join(NGINX_TEMP_FILE)
    }

    fn ensure_dirs(&self) -> Result<(), String> {
        let nginx_dir = self.nginx_dir();
        let dirs = [
            nginx_dir.clone(),
            nginx_dir.join("logs"),
            nginx_dir.join("tmp"),
            nginx_dir.join("tmp/client_body"),
            nginx_dir.join("tmp/proxy"),
            nginx_dir.join("tmp/fastcgi"),
            nginx_dir.join("tmp/uwsgi"),
            nginx_dir.join("tmp/scgi"),
        ];
        for dir in dirs {
            std::fs::create_dir_all(&dir)
                .map_err(|err| format!("创建 nginx 目录 {} 失败：{err}", dir.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }
        }
        Ok(())
    }

    fn sync_running(&self) {
        let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
        snap.running = self.child.is_some();
        snap.pid = self.child.as_ref().and_then(|child| child.id());
    }

    async fn record_last_apply(&mut self, ok: bool, message: String) -> ApplyResult {
        let result = ApplyResult {
            ok,
            at: db::now_iso(),
            message,
        };
        self.last_apply = Some(result.clone());
        {
            let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
            snap.last_apply = Some(result.clone());
        }
        match serde_json::to_string(&result) {
            Ok(json) => {
                if let Err(err) =
                    settings::set_value(&self.db, settings::KEY_NGINX_LAST_APPLY, &json).await
                {
                    warn!(%err, "持久化 nginx 最近应用结果失败");
                }
            }
            Err(err) => warn!(%err, "序列化 nginx 最近应用结果失败"),
        }
        result
    }

    fn stderr_tail_text(&self) -> Option<String> {
        let tail = self.stderr_tail.lock().expect("stderr 缓冲锁未被污染");
        if tail.is_empty() {
            None
        } else {
            Some(tail.iter().cloned().collect::<Vec<_>>().join(" | "))
        }
    }

    /// 启动 nginx 子进程（不校验配置，调用方负责）。
    async fn spawn_child(&mut self) -> Result<(), String> {
        if !self.bin.is_file() {
            return Err(format!(
                "未找到 nginx 可执行文件：{}（请确认镜像内已安装 nginx）",
                self.bin.display()
            ));
        }
        let config_path = self.config_path();
        if !config_path.is_file() {
            return Err(format!(
                "nginx 配置不存在：{}（请先保存并应用配置）",
                config_path.display()
            ));
        }
        self.ensure_dirs()?;
        self.stderr_tail
            .lock()
            .expect("stderr 缓冲锁未被污染")
            .clear();
        let mut command = Command::new(&self.bin);
        command
            .arg("-c")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|err| format!("启动 nginx 失败：{err}"))?;
        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, false, self.stderr_tail.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, true, self.stderr_tail.clone());
        }
        info!(pid = child.id(), bin = %self.bin.display(), "nginx 已启动");
        self.child = Some(child);
        self.started_at = Some(Instant::now());
        self.next_restart = None;
        self.sync_running();
        Ok(())
    }

    /// 停止子进程：先 SIGTERM，宽限期后仍在则强杀。
    async fn stop_child(&mut self) {
        let Some(mut child) = self.child.take() else {
            self.sync_running();
            return;
        };
        let pid = child.id();
        #[cfg(unix)]
        if let Some(pid) = pid {
            // SAFETY: 给刚 spawn 的子进程发 SIGTERM；pid 来自仍存活的 Child 句柄。
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
        #[cfg(not(unix))]
        let _ = pid;
        if tokio::time::timeout(STOP_GRACE, child.wait())
            .await
            .is_err()
        {
            warn!(?pid, "nginx 未在宽限期内退出，强制结束");
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        self.started_at = None;
        self.sync_running();
    }

    async fn apply(&mut self) -> Result<ApplyResult, String> {
        let settings = match Settings::load(&self.db, &self.config).await {
            Ok(settings) => settings,
            Err(err) => {
                let message = format!("读取设置失败：{err}");
                self.record_last_apply(false, message.clone()).await;
                return Err(message);
            }
        };
        self.enabled = settings.nginx_enabled;
        self.http_port = settings.nginx_http_port;
        let desired_bin = self.selected_bin(&settings);
        if desired_bin != self.bin {
            self.set_bin_path(desired_bin);
        }
        {
            let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
            snap.enabled = self.enabled;
            snap.http_port = self.http_port;
        }
        if !self.enabled {
            self.stop_child().await;
            let message = "Nginx 未启用（已停止运行）".to_string();
            return Ok(self.record_last_apply(true, message).await);
        }
        if !self.bin.is_file() {
            let message = format!(
                "未找到 nginx 可执行文件：{}（请确认镜像内已安装 nginx）",
                self.bin.display()
            );
            self.record_last_apply(false, message.clone()).await;
            db::log_event(
                &self.db,
                None,
                "error",
                &format!("应用 nginx 配置失败：{message}"),
                &format!("Failed to apply nginx config: {message}"),
            )
            .await;
            return Err(message);
        }
        self.ensure_dirs()?;

        let domains = domains::list(&self.db)
            .await
            .map_err(|err| format!("读取域名失败：{err}"))?;
        let sites = list_sites(&self.db)
            .await
            .map_err(|err| format!("读取 Nginx 站点失败：{err}"))?;
        let streams = list_streams(&self.db)
            .await
            .map_err(|err| format!("读取 TCP 代理失败：{err}"))?;
        let stream_builtin = binary_has_builtin_stream(&self.bin);
        let stream_module = if stream_builtin {
            None
        } else {
            detect_stream_module(&self.config.data_dir)
        };
        let rendered = render_config(
            self.http_port,
            &domains,
            &sites,
            &streams,
            &self.config.data_dir,
            stream_module.as_deref(),
            stream_builtin,
        );
        if rendered.needs_stream_module && stream_module.is_none() {
            let message = "启用 TCP 端口代理需要 nginx stream 动态模块（libnginx-mod-stream），但当前环境未找到该模块".to_string();
            return Err(self.fail_apply(message).await);
        }

        let temp = self.temp_path();
        let config_path = self.config_path();
        let backup_path = self.backup_path();
        if let Err(err) = write_private_file(&temp, rendered.conf.as_bytes()) {
            return Err(self.fail_apply(format!("写入临时配置失败：{err}")).await);
        }

        // 1. nginx -t 校验
        let test = Command::new(&self.bin)
            .arg("-t")
            .arg("-c")
            .arg(&temp)
            .output()
            .await;
        let test_error = match test {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(format!(
                "nginx -t 校验失败：{}",
                output_excerpt(&output.stderr, &output.stdout)
                    .unwrap_or_else(|| format!("退出码 {:?}", output.status.code()))
            )),
            Err(err) => Some(format!("无法执行 nginx -t：{err}")),
        };
        if let Some(message) = test_error {
            let _ = std::fs::remove_file(&temp);
            return Err(self.fail_apply(message).await);
        }

        // 2. 备份旧配置并原子替换
        let had_previous = config_path.is_file();
        if had_previous && let Err(err) = copy_private_file(&config_path, &backup_path) {
            let _ = std::fs::remove_file(&temp);
            return Err(self
                .fail_apply(format!("备份 nginx.conf 失败：{err}"))
                .await);
        }
        if let Err(err) = std::fs::rename(&temp, &config_path) {
            let _ = std::fs::remove_file(&temp);
            return Err(self
                .fail_apply(format!("替换 nginx.conf 失败：{err}"))
                .await);
        }

        // 3. 应用配置：
        //    - nginx 已在运行：发送 SIGHUP 平滑重载（master 拉起新 worker，旧 worker 把手上的
        //      请求处理完再退出）。不能停进程重启——保存配置的请求本身可能正穿过内置 nginx
        //      （例如用 https://app.koeika.cn/frpcert 打开面板），停掉旧进程会让这次请求被切断，
        //      浏览器只能收到网关错误（frpc 侧表现为 502 / 504），尽管配置其实已经保存成功。
        //    - nginx 尚未运行（首次启用 / 进程已退出）：启动新进程并观察存活。
        let was_running = match self.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) | Err(_) => {
                    self.child = None;
                    self.sync_running();
                    false
                }
            },
            None => false,
        };
        let outcome = if was_running {
            self.reload_child().await
        } else {
            match self.spawn_child().await {
                Ok(()) => {
                    if !self.observe.is_zero() {
                        tokio::time::sleep(self.observe).await;
                    }
                    let exited = match self.child.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) => Some(status.code()),
                            Ok(None) => None,
                            Err(err) => {
                                warn!(%err, "查询 nginx 子进程状态失败");
                                None
                            }
                        },
                        None => Some(None),
                    };
                    match exited {
                        Some(code) => {
                            self.child = None;
                            self.sync_running();
                            let code_text = code
                                .map(|code| code.to_string())
                                .unwrap_or_else(|| "未知".into());
                            Err(match self.stderr_tail_text() {
                                Some(tail) => {
                                    format!("nginx 启动后立即退出（退出码 {code_text}：{tail}）")
                                }
                                None => format!("nginx 启动后立即退出（退出码 {code_text}）"),
                            })
                        }
                        None => Ok(()),
                    }
                }
                Err(err) => Err(err),
            }
        };
        if let Err(reason) = outcome {
            let message = self.rollback(had_previous, reason).await;
            return Err(message);
        }

        // 4. 成功
        let action = if was_running {
            "已应用并平滑重载 nginx"
        } else {
            "已应用并启动 nginx"
        };
        let action_en = if was_running {
            "Applied config and gracefully reloaded nginx"
        } else {
            "Applied config and started nginx"
        };
        let mut message = format!(
            "{action}（{} 个站点 / {} 条路由、{} 个 TCP 代理）",
            rendered.site_count, rendered.route_count, rendered.stream_count
        );
        let mut message_en = format!(
            "{action_en} ({} site(s) / {} route(s), {} TCP proxies)",
            rendered.site_count, rendered.route_count, rendered.stream_count
        );
        if !rendered.skipped.is_empty() {
            message.push('；');
            message.push_str(&rendered.skipped.join("；"));
            message_en.push_str("; ");
            message_en.push_str(&rendered.skipped.join("; "));
        }
        let result = self.record_last_apply(true, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "info",
            &format!("nginx 配置已应用：{message}"),
            &format!("nginx config applied: {message_en}"),
        )
        .await;
        self.backoff = INITIAL_BACKOFF;
        Ok(result)
    }

    async fn fail_apply(&mut self, message: String) -> String {
        self.record_last_apply(false, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "error",
            &format!("应用 nginx 配置失败：{message}"),
            &format!("Failed to apply nginx config: {message}"),
        )
        .await;
        message
    }

    /// 向正在运行的 nginx 主进程发送 SIGHUP 平滑重载，并确认新 worker 已经起来。
    ///
    /// 旧 worker 会把手上的在途请求（包括触发这次保存的请求本身）处理完再退出，
    /// 因此通过内置 nginx 访问面板时保存配置不会再被切断。
    async fn reload_child(&mut self) -> Result<(), String> {
        let Some(child) = self.child.as_ref() else {
            return Err("nginx 未在运行，无法重载".to_string());
        };
        let Some(pid) = child.id() else {
            return Err("无法获取 nginx 主进程 PID".to_string());
        };
        #[cfg(not(unix))]
        {
            let _ = (pid,);
            return Err("当前平台不支持向 nginx 发送重载信号".to_string());
        }
        #[cfg(unix)]
        {
            // SAFETY: 向仍在运行的 nginx 主进程发送 SIGHUP 触发平滑重载。
            unsafe {
                libc::kill(pid as i32, libc::SIGHUP);
            }
            self.stderr_tail
                .lock()
                .expect("stderr 缓冲锁未被污染")
                .clear();
            let before = child_pids(pid);
            let deadline = Instant::now() + self.observe.max(Duration::from_millis(800));
            loop {
                if let Some(child) = self.child.as_mut()
                    && let Ok(Some(status)) = child.try_wait()
                {
                    self.child = None;
                    self.sync_running();
                    let code_text = status
                        .code()
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".into());
                    return Err(match self.stderr_tail_text() {
                        Some(tail) => {
                            format!("nginx 重载后退出（退出码 {code_text}：{tail}）")
                        }
                        None => format!("nginx 重载后退出（退出码 {code_text}）"),
                    });
                }
                if let Some(before) = before.as_ref()
                    && let Some(after) = child_pids(pid)
                    && after.iter().any(|worker| !before.contains(worker))
                {
                    debug!(pid, "nginx 已拉起新 worker，配置平滑重载生效");
                    return Ok(());
                }
                if Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if let Some(before) = before.as_ref()
                && let Some(after) = child_pids(pid)
                && !after.iter().any(|worker| !before.contains(worker))
            {
                return Err(
                    "nginx 重载未生效：主进程仍在运行但没有新的 worker（可能是新监听端口被占用），请查看错误日志"
                        .to_string(),
                );
            }
            Ok(())
        }
    }

    async fn rollback(&mut self, had_previous: bool, reason: String) -> String {
        let master_alive = match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        };
        let config_path = self.config_path();
        let backup_path = self.backup_path();
        let mut message = reason;
        if had_previous {
            if let Err(err) = std::fs::copy(&backup_path, &config_path) {
                warn!(%err, "恢复 nginx.conf 备份失败");
                message = format!("{message}；且恢复备份失败：{err}");
            } else if master_alive {
                // 旧主进程仍在（例如平滑重载未生效）：恢复文件后再发一次 SIGHUP 回到旧配置，
                // 这样不会像重启那样切断已经在处理的请求。
                match self.reload_child().await {
                    Ok(()) => message = format!("{message}；已回滚到上一份配置"),
                    Err(err) => {
                        warn!(%err, "恢复备份后重载 nginx 失败，改为重启旧配置");
                        self.stop_child().await;
                        match self.spawn_child().await {
                            Ok(()) => message = format!("{message}；已回滚到上一份配置"),
                            Err(err) => {
                                warn!(%err, "回滚后重启 nginx 失败");
                                message =
                                    format!("{message}；已恢复旧配置但重启 nginx 失败：{err}");
                            }
                        }
                    }
                }
            } else {
                self.stop_child().await;
                match self.spawn_child().await {
                    Ok(()) => message = format!("{message}；已回滚到上一份配置"),
                    Err(err) => {
                        warn!(%err, "回滚后重启 nginx 失败");
                        message = format!("{message}；已恢复旧配置但重启 nginx 失败：{err}");
                    }
                }
            }
        } else {
            self.stop_child().await;
            let _ = std::fs::remove_file(&config_path);
            message = format!("{message}；没有可回滚的旧配置，已移除 nginx.conf");
        }
        self.record_last_apply(false, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "error",
            &format!("应用 nginx 配置失败：{message}"),
            &format!("Failed to apply nginx config: {message}"),
        )
        .await;
        message
    }

    async fn restart(&mut self) -> Result<(), String> {
        self.refresh_settings_meta().await;
        if !self.enabled {
            return Err("Nginx 未启用，请先在 反代服务页面开启".into());
        }
        if !self.bin.is_file() {
            let message = format!(
                "未找到 nginx 可执行文件：{}（请确认镜像内已安装 nginx）",
                self.bin.display()
            );
            let message_en = format!(
                "nginx binary not found: {} (please make sure nginx is installed in the image)",
                self.bin.display()
            );
            self.record_last_apply(false, message.clone()).await;
            db::log_event(&self.db, None, "error", &message, &message_en).await;
            return Err(message);
        }
        self.ensure_dirs()?;
        // 已在运行时先平滑重载（不打断通过 nginx 访问的页面请求）；重载失败再退回完整重启。
        let was_running = match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        };
        if was_running {
            match self.reload_child().await {
                Ok(()) => {
                    db::log_event(
                        &self.db,
                        None,
                        "info",
                        "手动重启 nginx 成功（平滑重载）",
                        "Manually restarted nginx successfully (graceful reload)",
                    )
                    .await;
                    return Ok(());
                }
                Err(err) => {
                    warn!(%err, "平滑重载 nginx 失败，改为完整重启");
                }
            }
        }
        self.stop_child().await;
        match self.spawn_child().await {
            Ok(()) => {
                db::log_event(
                    &self.db,
                    None,
                    "info",
                    "手动重启 nginx 成功",
                    "Manually restarted nginx successfully",
                )
                .await;
                Ok(())
            }
            Err(err) => {
                let message = format!("重启 nginx 失败：{err}");
                let message_en = format!("Failed to restart nginx: {err}");
                self.record_last_apply(false, message.clone()).await;
                db::log_event(&self.db, None, "error", &message, &message_en).await;
                Err(message)
            }
        }
    }

    async fn on_child_exit(&mut self, status: std::io::Result<std::process::ExitStatus>) {
        let code = status.ok().and_then(|status| status.code());
        let exit = ExitInfo {
            code,
            at: db::now_iso(),
        };
        self.last_exit = Some(exit.clone());
        self.restarts += 1;
        {
            let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
            snap.running = false;
            snap.pid = None;
            snap.last_exit = Some(exit);
            snap.restarts = self.restarts;
        }
        if let Some(started) = self.started_at
            && started.elapsed() >= STABLE_RUN
        {
            self.backoff = INITIAL_BACKOFF;
        }
        self.started_at = None;
        if !self.enabled || !self.bin.is_file() {
            self.next_restart = None;
            return;
        }
        let delay = self.backoff;
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
        self.next_restart = Some(Instant::now() + delay);
        let code_text = code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "未知".into());
        let code_text_en = code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".into());
        warn!(code = ?code, delay_ms = delay.as_millis() as u64, "nginx 意外退出，稍后重启");
        db::log_event(
            &self.db,
            None,
            "warn",
            &format!(
                "nginx 意外退出（退出码 {code_text}），{:.1} 秒后重启",
                delay.as_secs_f64()
            ),
            &format!(
                "nginx exited unexpectedly (exit code {code_text_en}), restarting in {:.1} seconds",
                delay.as_secs_f64()
            ),
        )
        .await;
    }
}

async fn wait_child(child: &mut Option<Child>) -> std::io::Result<std::process::ExitStatus> {
    child.as_mut().expect("仅在 child 存在时等待").wait().await
}

/// 读取主进程当前直接子进程（nginx worker）的 PID；非 Linux 或不可读时返回 `None`
/// （此时重载结果只按主进程仍存活判断）。
fn child_pids(pid: u32) -> Option<Vec<u32>> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).ok()?;
    Some(
        raw.split_whitespace()
            .filter_map(|part| part.parse::<u32>().ok())
            .collect(),
    )
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await,
        None => std::future::pending().await,
    }
}

fn output_excerpt(stderr: &[u8], stdout: &[u8]) -> Option<String> {
    let mut lines = Vec::new();
    for bytes in [stderr, stdout] {
        for line in String::from_utf8_lossy(bytes).lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !lines.iter().any(|existing| existing == trimmed) {
                lines.push(trimmed.to_string());
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(2);
    let mut text = lines[start..].join(" | ");
    if text.chars().count() > 300 {
        text = text.chars().take(300).collect::<String>() + "…";
    }
    Some(text)
}

fn spawn_log_reader<R>(reader: R, is_stderr: bool, tail: Arc<StdMutex<VecDeque<String>>>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    if line.trim().is_empty() {
                        continue;
                    }
                    if is_stderr {
                        warn!(target: "nginx", "{line}");
                        let mut tail = tail.lock().expect("stderr 缓冲锁未被污染");
                        if tail.len() >= STDERR_TAIL_LINES {
                            tail.pop_front();
                        }
                        tail.push_back(line);
                    } else {
                        info!(target: "nginx", "{line}");
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    debug!(%err, "读取 nginx 输出失败");
                    break;
                }
            }
        }
    });
}

fn write_private_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn copy_private_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// 判断 sqlx 错误是否为 UNIQUE 约束冲突（站点域名重复）。
pub fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(|db_err| db_err.is_unique_violation())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain_row(id: i64, domain: &str, extra_domains: &str) -> DomainRow {
        DomainRow {
            id,
            domain: domain.into(),
            extra_domains: extra_domains.into(),
            proxy_name: String::new(),
            dns_provider: "aliyun".into(),
            local_addr: "127.0.0.1:8080".into(),
            host_header_rewrite: String::new(),
            enabled: 1,
            cert_source: "acme".into(),
            cert_not_after: None,
            last_renew_at: None,
            last_error: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn site(id: i64, domain: &str, enabled: i64, routes: Vec<NginxRoute>) -> NginxSite {
        NginxSite {
            id,
            domain: domain.into(),
            enabled,
            routes,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn stream(id: i64, name: &str, enabled: i64, port: u16, upstream: &str) -> NginxStream {
        NginxStream {
            id,
            name: name.into(),
            enabled,
            listen_addr: "0.0.0.0".into(),
            listen_port: i64::from(port),
            upstream: upstream.into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn normalizes_route_paths() {
        assert_eq!(normalize_route_path("/").unwrap(), "/");
        assert_eq!(normalize_route_path(" /music/ ").unwrap(), "/music");
        assert_eq!(normalize_route_path("/a/b/").unwrap(), "/a/b");
        assert_eq!(normalize_route_path("///").unwrap(), "/");
        assert!(normalize_route_path("").is_err());
        assert!(normalize_route_path("music").is_err());
        assert!(normalize_route_path("/a b").is_err());
        assert!(normalize_route_path("/a;b").is_err());
        assert!(normalize_route_path("/中文").is_err());
    }

    #[test]
    fn normalizes_http_upstreams() {
        assert_eq!(
            normalize_http_upstream(" http://127.0.0.1:8080/ ").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_http_upstream("HTTP://192.168.1.20:8080").unwrap(),
            "http://192.168.1.20:8080"
        );
        assert_eq!(
            normalize_http_upstream("https://LAN.Example.com").unwrap(),
            "https://lan.example.com"
        );
        assert_eq!(
            normalize_http_upstream("http://[::1]:9000").unwrap(),
            "http://[::1]:9000"
        );
        assert!(normalize_http_upstream("192.168.1.20:8080").is_err());
        assert!(normalize_http_upstream("ftp://192.168.1.20").is_err());
        assert!(normalize_http_upstream("http://192.168.1.20:8080/api").is_err());
        assert!(normalize_http_upstream("http://user@192.168.1.20:8080").is_err());
        assert!(normalize_http_upstream("http://192.168.1.20:0").is_err());
        assert!(normalize_http_upstream("http://192.168.1.20:70000").is_err());
        assert!(normalize_http_upstream("http://bad host:80").is_err());
    }

    #[test]
    fn normalizes_stream_upstreams_and_listen() {
        assert_eq!(
            normalize_stream_upstream(" 192.168.1.5:3389 ").unwrap(),
            "192.168.1.5:3389"
        );
        assert_eq!(
            normalize_stream_upstream("LAN.Example.com:1234").unwrap(),
            "lan.example.com:1234"
        );
        assert_eq!(
            normalize_stream_upstream("[::1]:25565").unwrap(),
            "[::1]:25565"
        );
        assert!(normalize_stream_upstream("192.168.1.5").is_err());
        assert!(normalize_stream_upstream("http://192.168.1.5:3389").is_err());
        assert!(normalize_stream_upstream("192.168.1.5:0").is_err());
        assert_eq!(
            validate_stream_listen_addr("127.0.0.1").unwrap(),
            "127.0.0.1"
        );
        assert_eq!(validate_stream_listen_addr("0.0.0.0").unwrap(), "0.0.0.0");
        assert!(validate_stream_listen_addr("192.168.1.5").is_err());
        assert!(validate_stream("", "127.0.0.1", 8443, "192.168.1.5:3389").is_ok());
        assert!(validate_stream("rdp", "127.0.0.1", 0, "192.168.1.5:3389").is_err());
    }

    #[test]
    fn validates_routes_and_rejects_duplicates() {
        let routes = vec![
            NginxRoute::new("/", "http://127.0.0.1:80"),
            NginxRoute::new(" /music/ ", "http://192.168.1.20:8096"),
        ];
        let normalized = validate_routes(&routes).unwrap();
        assert_eq!(normalized[0].path, "/");
        assert_eq!(normalized[1].path, "/music");
        assert!(normalized[0].websocket);
        assert!(validate_routes(&[]).is_err());
        assert!(
            validate_routes(&[
                NginxRoute::new("/music", "http://127.0.0.1:1"),
                NginxRoute::new("/music/", "http://127.0.0.1:2"),
            ])
            .is_err()
        );
        let mut route = NginxRoute::new("/x", "http://127.0.0.1:80");
        route.host_header = "internal.example.com:8080".into();
        assert!(validate_route(&route).is_ok());
        route.host_header = "evil; return 200".into();
        assert!(validate_route(&route).is_err());
    }

    #[test]
    fn detects_stream_port_conflicts() {
        let existing = vec![stream(1, "rdp", 1, 8443, "192.168.1.5:3389")];
        let candidate = validate_stream("vnc", "127.0.0.1", 8443, "192.168.1.10:5900").unwrap();
        assert!(check_stream_conflicts(&existing, &candidate, None, 18080).is_err());
        assert!(check_stream_conflicts(&existing, &candidate, Some(1), 18080).is_ok());
        let candidate =
            validate_stream("http-conflict", "127.0.0.1", 18080, "127.0.0.1:1").unwrap();
        assert!(check_stream_conflicts(&existing, &candidate, None, 18080).is_err());
        let candidate = validate_stream("other", "127.0.0.1", 8444, "127.0.0.1:1").unwrap();
        assert!(check_stream_conflicts(&existing, &candidate, None, 18080).is_ok());
    }

    #[test]
    fn frpc_routes_only_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::from_lookup(|key| match key {
            "DATA_DIR" => Some(dir.path().display().to_string()),
            "ADMIN_PASSWORD" => Some("pw".into()),
            "SESSION_SECRET" => Some("0123456789abcdef0123456789abcdef".into()),
            _ => None,
        })
        .unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let pool = rt.block_on(db::open(&config.data_dir)).unwrap();
        let mut settings = rt.block_on(Settings::load(&pool, &config)).unwrap();
        let sites = vec![
            site(
                1,
                "app.example.com",
                1,
                vec![NginxRoute::new("/", "http://127.0.0.1:80")],
            ),
            site(
                2,
                "off.example.com",
                0,
                vec![NginxRoute::new("/", "http://127.0.0.1:80")],
            ),
        ];
        assert!(frpc_route_ports(&settings, &sites).is_empty());
        settings.nginx_enabled = true;
        settings.nginx_http_port = 18080;
        let routes = frpc_route_ports(&settings, &sites);
        assert_eq!(routes.get("app.example.com"), Some(&18080));
        assert!(!routes.contains_key("off.example.com"));
    }

    #[test]
    fn renders_http_sites_streams_and_skips_invalid() {
        let domains = vec![
            domain_row(1, "app.example.com", "www.example.com"),
            domain_row(2, "off.example.com", ""),
        ];
        let sites = vec![
            site(
                1,
                "app.example.com",
                1,
                vec![
                    NginxRoute::new("/", "http://127.0.0.1:80"),
                    NginxRoute {
                        path: "/music".into(),
                        upstream: "http://192.168.1.20:8096".into(),
                        strip_prefix: true,
                        websocket: true,
                        host_header: String::new(),
                    },
                    NginxRoute {
                        path: "/api".into(),
                        upstream: "https://192.168.1.30:9443".into(),
                        strip_prefix: false,
                        websocket: false,
                        host_header: "backend.internal".into(),
                    },
                ],
            ),
            site(
                2,
                "off.example.com",
                0,
                vec![NginxRoute::new("/", "http://127.0.0.1:81")],
            ),
            site(
                3,
                "missing.example.com",
                1,
                vec![NginxRoute::new("/", "http://127.0.0.1:82")],
            ),
        ];
        let streams = vec![
            stream(1, "rdp", 1, 8443, "192.168.1.5:3389"),
            stream(2, "disabled", 0, 8444, "127.0.0.1:1"),
        ];
        let module = Path::new("/usr/lib/nginx/modules/ngx_stream_module.so");
        let rendered = render_config(
            18080,
            &domains,
            &sites,
            &streams,
            Path::new("/tmp/frpcert-test"),
            Some(module),
            false,
        );
        assert_eq!(rendered.site_count, 1);
        assert_eq!(rendered.route_count, 3);
        assert_eq!(rendered.stream_count, 1);
        assert!(rendered.needs_stream_module);
        assert_eq!(rendered.skipped.len(), 1);
        assert!(rendered.skipped[0].contains("missing.example.com"));
        let conf = rendered.conf;
        assert!(
            conf.contains("load_module \"/usr/lib/nginx/modules/ngx_stream_module.so\";"),
            "{conf}"
        );
        assert!(conf.contains("user root;"), "{conf}");
        assert!(conf.contains("daemon off;"), "{conf}");
        assert!(
            conf.contains("listen 127.0.0.1:18080 default_server;"),
            "{conf}"
        );
        assert!(conf.contains("return 404;"), "{conf}");
        assert!(
            conf.contains("server_name app.example.com www.example.com;"),
            "{conf}"
        );
        assert!(!conf.contains("off.example.com"), "{conf}");
        assert!(conf.contains("location = /music {"), "{conf}");
        assert!(conf.contains("location /music/ {"), "{conf}");
        assert!(
            conf.contains("proxy_pass http://192.168.1.20:8096/;"),
            "{conf}"
        );
        assert!(conf.contains("proxy_set_header Host $host;"), "{conf}");
        assert!(
            conf.contains("proxy_set_header Upgrade $http_upgrade;"),
            "{conf}"
        );
        assert!(conf.contains("proxy_pass http://127.0.0.1:80;"), "{conf}");
        assert!(
            conf.contains("proxy_pass https://192.168.1.30:9443;"),
            "{conf}"
        );
        assert!(
            conf.contains("proxy_set_header Host backend.internal;"),
            "{conf}"
        );
        assert!(conf.contains("proxy_ssl_server_name on;"), "{conf}");
        assert!(conf.contains("connection_upgrade"), "{conf}");
        assert!(conf.contains("stream {"), "{conf}");
        assert!(conf.contains("log_format stream_basic"), "{conf}");
        assert!(conf.contains("stream-access.log\" stream_basic;"), "{conf}");
        assert!(conf.contains("listen 0.0.0.0:8443;"), "{conf}");
        assert!(conf.contains("proxy_pass 192.168.1.5:3389;"), "{conf}");
        assert!(!conf.contains("8444"), "{conf}");
    }

    #[test]
    fn renders_without_stream_block_when_no_streams() {
        let domains = vec![domain_row(1, "app.example.com", "")];
        let sites = vec![site(
            1,
            "app.example.com",
            1,
            vec![NginxRoute::new("/", "http://127.0.0.1:80")],
        )];
        let rendered = render_config(
            18080,
            &domains,
            &sites,
            &[],
            Path::new("/data"),
            None,
            false,
        );
        assert!(!rendered.needs_stream_module);
        assert!(!rendered.conf.contains("load_module"));
        assert!(!rendered.conf.contains("stream {"));
        assert!(rendered.conf.contains("server_name app.example.com;"));
        assert!(rendered.conf.contains("location / {"));
        assert!(rendered.conf.contains("proxy_pass http://127.0.0.1:80;"));
    }

    #[test]
    fn reads_log_tail_limited_and_rejects_unknown_kind() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::from_lookup(|key| match key {
            "DATA_DIR" => Some(dir.path().display().to_string()),
            "ADMIN_PASSWORD" => Some("pw".into()),
            "SESSION_SECRET" => Some("0123456789abcdef0123456789abcdef".into()),
            _ => None,
        })
        .unwrap();
        let logs = dir.path().join("nginx/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("error.log"), "line1\nline2\nline3\n").unwrap();
        let view = read_log_tail(&config, "error", 2).unwrap();
        assert!(view.exists);
        assert_eq!(view.content, "line2\nline3");
        assert!(!read_log_tail(&config, "stream", 10).unwrap().exists);
        assert!(read_log_tail(&config, "../etc/passwd", 10).is_err());
    }
}

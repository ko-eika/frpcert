//! 域名数据：校验、增删改查、证书状态计算（从证书文件 / 数据库字段推导）。

use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

pub const CERT_STATUS_MISSING: &str = "missing";
pub const CERT_STATUS_ISSUING: &str = "issuing";
pub const CERT_STATUS_VALID: &str = "valid";
pub const CERT_STATUS_EXPIRING: &str = "expiring";
pub const CERT_STATUS_EXPIRED: &str = "expired";
pub const CERT_STATUS_ERROR: &str = "error";

/// 证书来源：自动签发（Let's Encrypt DNS-01）。
pub const CERT_SOURCE_ACME: &str = "acme";
/// 证书来源：管理员自定义上传（不自动续签）。
pub const CERT_SOURCE_UPLOAD: &str = "upload";

/// 自动签发的 DNS-01 解析服务商：阿里云云解析。
pub const DNS_PROVIDER_ALIYUN: &str = "aliyun";
/// 自动签发的 DNS-01 解析服务商：腾讯云 DNSPod。
pub const DNS_PROVIDER_TENCENT: &str = "tencent";

/// 规范化 DNS 服务商取值；空串回落到阿里云。
pub fn normalize_dns_provider(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "aliyun" | "alidns" | "ali" => Ok(DNS_PROVIDER_ALIYUN.to_string()),
        "tencent" | "tencentcloud" | "dnspod" | "tx" => Ok(DNS_PROVIDER_TENCENT.to_string()),
        other => Err(format!(
            "DNS 服务商只能是 aliyun（阿里云云解析）或 tencent（腾讯云 DNSPod），收到「{other}」"
        )),
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct DomainRow {
    pub id: i64,
    pub domain: String,
    pub extra_domains: String,
    /// 自定义 frpc 代理名称；空字符串表示默认 `web-<id>`。
    pub proxy_name: String,
    /// 自动签发时使用的 DNS 服务商：`aliyun` / `tencent`。
    pub dns_provider: String,
    pub local_addr: String,
    pub host_header_rewrite: String,
    pub enabled: i64,
    pub cert_source: String,
    pub cert_not_after: Option<String>,
    pub last_renew_at: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 通过校验、规范化后的域名字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedDomain {
    pub domain: String,
    pub extra_domains: String,
    /// 自定义 frpc 代理名称；空字符串表示默认 `web-<id>`。
    pub proxy_name: String,
    /// 自动签发时使用的 DNS 服务商：`aliyun` / `tencent`。
    pub dns_provider: String,
    pub local_addr: String,
    pub host_header_rewrite: String,
    pub enabled: bool,
}

impl ValidatedDomain {
    pub fn new(
        domain: &str,
        extra_domains: &str,
        local_addr: &str,
        host_header_rewrite: &str,
        enabled: bool,
    ) -> Result<Self, String> {
        let domain = crate::acme::normalize_domain(domain, false).map_err(|err| err.to_string())?;
        let extra_domains = normalize_extra_domains(extra_domains, &domain)?;
        let local_addr = validate_local_addr(local_addr)?;
        let host_header_rewrite = validate_host_header_rewrite(host_header_rewrite)?;
        Ok(Self {
            domain,
            extra_domains,
            proxy_name: String::new(),
            dns_provider: DNS_PROVIDER_ALIYUN.to_string(),
            local_addr,
            host_header_rewrite,
            enabled,
        })
    }
}

/// 对前端返回的证书信息（不含私钥）。
#[derive(Debug, Clone, Default, Serialize)]
pub struct CertInfo {
    pub status: String,
    /// `acme` = 自动签发；`upload` = 自定义上传（不自动续签）。
    pub cert_source: String,
    pub not_before: Option<String>,
    pub not_after: Option<String>,
    pub days_left: Option<i64>,
    pub issuer: Option<String>,
    pub serial: Option<String>,
    pub san: Vec<String>,
    pub last_error: Option<String>,
    pub last_renew_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DomainView {
    pub id: i64,
    pub domain: String,
    pub extra_domains: String,
    /// 实际写入 `frpc.toml` 的代理名称：自定义名称，或默认 `web-<id>`。
    pub proxy_name: String,
    /// 自动签发时使用的 DNS 服务商：`aliyun` / `tencent`。
    pub dns_provider: String,
    pub local_addr: String,
    pub host_header_rewrite: String,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub cert: CertInfo,
}

/// 证书目录：`<data_dir>/certs/<domain>/`。
pub fn cert_dir(data_dir: &Path, domain: &str) -> PathBuf {
    data_dir.join("certs").join(domain)
}

/// 计算域名的证书状态与元信息。
///
/// 优先从 `<data_dir>/certs/<domain>/cert.pem` 解析（证书文件是真实来源），
/// 没有文件时回落到数据库里的 `cert_not_after`。
pub fn cert_info(
    row: &DomainRow,
    data_dir: &Path,
    renew_days: i64,
    now: DateTime<Utc>,
) -> CertInfo {
    let mut info = CertInfo {
        last_error: row.last_error.clone().filter(|err| !err.is_empty()),
        last_renew_at: row.last_renew_at.clone(),
        cert_source: if row.cert_source.is_empty() {
            CERT_SOURCE_ACME.to_string()
        } else {
            row.cert_source.clone()
        },
        ..CertInfo::default()
    };

    let mut not_after: Option<DateTime<Utc>> = None;
    let cert_path = cert_dir(data_dir, &row.domain).join("cert.pem");
    if let Ok(pem) = std::fs::read_to_string(&cert_path)
        && let Ok(meta) = crate::acme::certfile::parse_leaf_cert(&pem)
    {
        info.not_before = Some(format_time(meta.not_before));
        info.not_after = Some(format_time(meta.not_after));
        info.issuer = Some(meta.issuer);
        info.serial = Some(meta.serial);
        info.san = meta.sans;
        not_after = Some(meta.not_after);
    }
    if not_after.is_none()
        && let Some(raw) = row.cert_not_after.as_deref()
    {
        not_after = DateTime::parse_from_rfc3339(raw)
            .ok()
            .map(|time| time.with_timezone(&Utc));
        info.not_after = not_after.map(format_time);
    }

    let days_left = not_after.map(|expiry| crate::acme::certfile::days_left(expiry, now));
    info.days_left = days_left;
    info.status = match (info.last_error.is_some(), not_after, days_left) {
        (true, _, _) => CERT_STATUS_ERROR,
        (false, None, _) => CERT_STATUS_MISSING,
        (false, Some(expiry), _) if expiry <= now => CERT_STATUS_EXPIRED,
        (false, Some(_), Some(days)) if days <= renew_days => CERT_STATUS_EXPIRING,
        _ => CERT_STATUS_VALID,
    }
    .to_string();
    info
}

/// 正在签发时把状态覆盖为 `issuing`（其余字段仍保留旧证书的信息）。
pub fn apply_issuing(info: &mut CertInfo, issuing: bool) {
    if issuing {
        info.status = CERT_STATUS_ISSUING.to_string();
    }
}

pub fn view(
    row: &DomainRow,
    data_dir: &Path,
    renew_days: i64,
    now: DateTime<Utc>,
    issuing: bool,
) -> DomainView {
    let mut cert = cert_info(row, data_dir, renew_days, now);
    apply_issuing(&mut cert, issuing);
    DomainView {
        id: row.id,
        domain: row.domain.clone(),
        extra_domains: row.extra_domains.clone(),
        proxy_name: effective_proxy_name(row),
        dns_provider: if row.dns_provider.is_empty() {
            DNS_PROVIDER_ALIYUN.to_string()
        } else {
            row.dns_provider.clone()
        },
        local_addr: row.local_addr.clone(),
        host_header_rewrite: row.host_header_rewrite.clone(),
        enabled: row.enabled != 0,
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
        cert,
    }
}

fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

// ── 校验 ─────────────────────────────────────────────────────────────

/// 默认的受管代理名称：`web-<域名 ID>`。
pub fn default_proxy_name(id: i64) -> String {
    format!("web-{id}")
}

/// 实际写入 `frpc.toml` 的代理名称：自定义名称优先，否则 `web-<id>`。
pub fn effective_proxy_name(row: &DomainRow) -> String {
    let custom = row.proxy_name.trim();
    if custom.is_empty() {
        default_proxy_name(row.id)
    } else {
        custom.to_string()
    }
}

/// 规范化域名对应的代理名称（空 / 等于自身默认 `web-<id>` → 空串，表示使用默认）。
///
/// 自定义名称只允许字母、数字、`_`、`-`、`.`，最长 64 字符；`web-<数字>` 保留给默认命名。
pub fn normalize_proxy_name(raw: &str, own_id: Option<i64>) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if let Some(id) = own_id
        && value == default_proxy_name(id)
    {
        return Ok(String::new());
    }
    crate::custom_proxies::validate_proxy_name(value)
}

/// 额外域名（SAN）：逗号分隔，可含泛域名，规范化后去重，且不重复主域名。
pub fn normalize_extra_domains(raw: &str, primary: &str) -> Result<String, String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let name = crate::acme::normalize_domain(part, true).map_err(|err| err.to_string())?;
        if name != primary && !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out.join(","))
}

/// 主机名（允许单级，如 `localhost`）。
pub fn is_valid_hostname(value: &str) -> bool {
    if value.is_empty() || value.len() > 253 {
        return false;
    }
    value.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// 校验后端地址 `host:port`（host 可为域名、IPv4 或 `[IPv6]`）。
pub fn validate_local_addr(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("后端地址不能为空".into());
    }
    if value.contains("://") || value.contains('/') {
        return Err(format!(
            "后端地址应为 host:port 形式（不带协议和路径）：{raw}"
        ));
    }
    let (host, port_str) =
        split_host_port(value).ok_or_else(|| format!("后端地址应为 host:port 形式：{raw}"))?;
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("端口不合法（应为 1..=65535）：{raw}"))?;
    if port == 0 {
        return Err("端口不能为 0".into());
    }
    let host_ok = if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        inner.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        host.parse::<std::net::Ipv4Addr>().is_ok() || is_valid_hostname(host)
    };
    if !host_ok {
        return Err(format!("后端地址的主机部分不合法：{raw}"));
    }
    Ok(format!("{host}:{port}"))
}

fn split_host_port(value: &str) -> Option<(&str, &str)> {
    if let Some(rest) = value.strip_prefix('[') {
        let (inner, tail) = rest.split_once(']')?;
        let port = tail.strip_prefix(':')?;
        if inner.is_empty() || port.is_empty() {
            return None;
        }
        // 连同中括号一起返回
        let host_len = inner.len() + 2;
        Some((&value[..host_len], port))
    } else {
        let (host, port) = value.rsplit_once(':')?;
        if host.is_empty() || port.is_empty() || host.contains(':') {
            return None;
        }
        Some((host, port))
    }
}

/// Host 头改写值：允许为空；非空时必须是合法主机名（可带端口）。
pub fn validate_host_header_rewrite(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.contains(char::is_whitespace) || value.contains('/') {
        return Err(format!("Host 改写值不合法：{raw}"));
    }
    let host = value.split_once(':').map(|(host, _)| host).unwrap_or(value);
    if is_valid_hostname(host) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(format!("Host 改写值不合法：{raw}"))
    }
}

// ── 数据库操作 ───────────────────────────────────────────────────────

pub async fn list(db: &SqlitePool) -> Result<Vec<DomainRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, domain, extra_domains, proxy_name, dns_provider, local_addr, host_header_rewrite, enabled, \
         cert_source, cert_not_after, last_renew_at, last_error, created_at, updated_at \
         FROM domains ORDER BY id ASC",
    )
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64) -> Result<Option<DomainRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, domain, extra_domains, proxy_name, dns_provider, local_addr, host_header_rewrite, enabled, \
         cert_source, cert_not_after, last_renew_at, last_error, created_at, updated_at \
         FROM domains WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn find_by_domain(
    db: &SqlitePool,
    domain: &str,
) -> Result<Option<DomainRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, domain, extra_domains, proxy_name, dns_provider, local_addr, host_header_rewrite, enabled, \
         cert_source, cert_not_after, last_renew_at, last_error, created_at, updated_at \
         FROM domains WHERE lower(domain) = lower(?)",
    )
    .bind(domain)
    .fetch_optional(db)
    .await
}

pub async fn insert(db: &SqlitePool, input: &ValidatedDomain) -> Result<DomainRow, sqlx::Error> {
    let now = crate::db::now_iso();
    let result = sqlx::query(
        "INSERT INTO domains (domain, extra_domains, proxy_name, dns_provider, local_addr, \
         host_header_rewrite, enabled, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&input.domain)
    .bind(&input.extra_domains)
    .bind(&input.proxy_name)
    .bind(&input.dns_provider)
    .bind(&input.local_addr)
    .bind(&input.host_header_rewrite)
    .bind(i64::from(input.enabled))
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await?;
    get(db, result.last_insert_rowid())
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

/// 更新域名。`reset_cert` 为真时清空证书相关字段（主域名变更后旧证书不再适用）。
pub async fn update(
    db: &SqlitePool,
    id: i64,
    input: &ValidatedDomain,
    reset_cert: bool,
) -> Result<DomainRow, sqlx::Error> {
    let now = crate::db::now_iso();
    if reset_cert {
        sqlx::query(
            "UPDATE domains SET domain = ?, extra_domains = ?, proxy_name = ?, dns_provider = ?, \
             local_addr = ?, host_header_rewrite = ?, enabled = ?, cert_not_after = NULL, \
             last_renew_at = NULL, last_error = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(&input.domain)
        .bind(&input.extra_domains)
        .bind(&input.proxy_name)
        .bind(&input.dns_provider)
        .bind(&input.local_addr)
        .bind(&input.host_header_rewrite)
        .bind(i64::from(input.enabled))
        .bind(&now)
        .bind(id)
        .execute(db)
        .await?;
    } else {
        sqlx::query(
            "UPDATE domains SET domain = ?, extra_domains = ?, proxy_name = ?, dns_provider = ?, \
             local_addr = ?, host_header_rewrite = ?, enabled = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&input.domain)
        .bind(&input.extra_domains)
        .bind(&input.proxy_name)
        .bind(&input.dns_provider)
        .bind(&input.local_addr)
        .bind(&input.host_header_rewrite)
        .bind(i64::from(input.enabled))
        .bind(&now)
        .bind(id)
        .execute(db)
        .await?;
    }
    get(db, id).await?.ok_or(sqlx::Error::RowNotFound)
}

/// 只切换域名启用状态（用于「代理配置」里对自动生成代理的启停，与域名管理记录同步）。
pub async fn set_enabled(db: &SqlitePool, id: i64, enabled: bool) -> Result<bool, sqlx::Error> {
    let now = crate::db::now_iso();
    let result = sqlx::query("UPDATE domains SET enabled = ?, updated_at = ? WHERE id = ?")
        .bind(i64::from(enabled))
        .bind(&now)
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn delete(db: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    // 先清掉挂在域名上的证书同步目标（没有外键约束，手动级联）
    sqlx::query("DELETE FROM deploy_targets WHERE domain_id = ?")
        .bind(id)
        .execute(db)
        .await?;
    let result = sqlx::query("DELETE FROM domains WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 证书签发成功：写入到期时间与续签时间，清空 `last_error`。
pub async fn record_issued(
    db: &SqlitePool,
    id: i64,
    not_after: &str,
    renewed_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE domains SET cert_not_after = ?, last_renew_at = ?, last_error = NULL, \
         updated_at = ? WHERE id = ?",
    )
    .bind(not_after)
    .bind(renewed_at)
    .bind(renewed_at)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// 自定义上传证书写入成功：标记来源为 `upload`，记录到期时间与上传时间，清空错误。
pub async fn record_uploaded(
    db: &SqlitePool,
    id: i64,
    not_after: &str,
    uploaded_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE domains SET cert_source = 'upload', cert_not_after = ?, last_renew_at = ?, \
         last_error = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(not_after)
    .bind(uploaded_at)
    .bind(uploaded_at)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// 切回自动签发：只改来源并清空错误，随后由调用方触发签发。
pub async fn mark_acme(db: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE domains SET cert_source = 'acme', last_error = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(crate::db::now_iso())
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// 证书签发失败：只写 `last_error`，保留旧证书与其余字段。
pub async fn record_error(db: &SqlitePool, id: i64, message: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE domains SET last_error = ?, updated_at = ? WHERE id = ?")
        .bind(message)
        .bind(crate::db::now_iso())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// 判断 sqlx 错误是否为唯一约束冲突（重复域名）。
pub fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.to_string().contains("UNIQUE constraint failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addr_accepts_host_port_forms() {
        assert_eq!(
            validate_local_addr("127.0.0.1:8080").unwrap(),
            "127.0.0.1:8080"
        );
        assert_eq!(
            validate_local_addr(" localhost:80 ").unwrap(),
            "localhost:80"
        );
        assert_eq!(
            validate_local_addr("backend.internal:3000").unwrap(),
            "backend.internal:3000"
        );
        assert_eq!(validate_local_addr("[::1]:8080").unwrap(), "[::1]:8080");
    }

    #[test]
    fn local_addr_rejects_bad_values() {
        for bad in [
            "",
            "127.0.0.1",
            "127.0.0.1:",
            ":8080",
            "127.0.0.1:0",
            "127.0.0.1:70000",
            "http://127.0.0.1:8080",
            "127.0.0.1:8080/path",
            "bad host:8080",
            "::1:8080",
            "[::1]8080",
            "[zzz]:8080",
        ] {
            assert!(validate_local_addr(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn extra_domains_normalized_and_deduped() {
        let extra = normalize_extra_domains(
            "*.Example.com, app.example.com, , *.example.com",
            "app.example.com",
        )
        .unwrap();
        // 主域名不出现在附加列表里，重复项去掉
        assert_eq!(extra, "*.example.com");
        assert_eq!(normalize_extra_domains("", "app.example.com").unwrap(), "");
        assert!(normalize_extra_domains("not a domain", "app.example.com").is_err());
    }

    #[test]
    fn host_header_rewrite_validation() {
        assert_eq!(validate_host_header_rewrite("").unwrap(), "");
        assert_eq!(
            validate_host_header_rewrite("App.Internal").unwrap(),
            "app.internal"
        );
        assert_eq!(
            validate_host_header_rewrite("localhost:8080").unwrap(),
            "localhost:8080"
        );
        assert!(validate_host_header_rewrite("bad host").is_err());
        assert!(validate_host_header_rewrite("a/b").is_err());
    }

    #[test]
    fn normalize_proxy_name_rules() {
        // 留空 / 等于自身默认名 → 使用默认 web-<id>
        assert_eq!(normalize_proxy_name("", None).unwrap(), "");
        assert_eq!(normalize_proxy_name("  ", Some(3)).unwrap(), "");
        assert_eq!(normalize_proxy_name("web-3", Some(3)).unwrap(), "");
        // 自定义名称
        assert_eq!(normalize_proxy_name(" blog ", Some(3)).unwrap(), "blog");
        assert_eq!(
            normalize_proxy_name("app_1.ssl", None).unwrap(),
            "app_1.ssl"
        );
        // 其他域名的默认名 / 非法字符 / 过长 → 拒绝
        assert!(normalize_proxy_name("web-4", Some(3)).is_err());
        assert!(normalize_proxy_name("web-1", None).is_err());
        assert!(normalize_proxy_name("bad name", None).is_err());
        assert!(normalize_proxy_name(&"a".repeat(65), None).is_err());
    }

    #[test]
    fn effective_proxy_name_prefers_custom() {
        let mut row = row(None, None);
        row.id = 7;
        assert_eq!(effective_proxy_name(&row), "web-7");
        row.proxy_name = "blog".into();
        assert_eq!(effective_proxy_name(&row), "blog");
    }

    #[test]
    fn hostname_rules() {
        assert!(is_valid_hostname("localhost"));
        assert!(is_valid_hostname("a-b.example.com"));
        assert!(!is_valid_hostname("-bad.example.com"));
        assert!(!is_valid_hostname("bad-.example.com"));
        assert!(!is_valid_hostname("a..b"));
        assert!(!is_valid_hostname(""));
    }

    fn row(cert_not_after: Option<&str>, last_error: Option<&str>) -> DomainRow {
        DomainRow {
            id: 1,
            domain: "app.example.com".into(),
            extra_domains: String::new(),
            proxy_name: String::new(),
            dns_provider: "aliyun".into(),
            local_addr: "127.0.0.1:8080".into(),
            host_header_rewrite: String::new(),
            enabled: 1,
            cert_source: "acme".into(),
            cert_not_after: cert_not_after.map(str::to_string),
            last_renew_at: None,
            last_error: last_error.map(str::to_string),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn cert_status_transitions() {
        let dir = tempfile::tempdir().unwrap();
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let iso = |days: i64| {
            (now + chrono::Duration::days(days)).to_rfc3339_opts(SecondsFormat::Secs, true)
        };

        let missing = cert_info(&row(None, None), dir.path(), 30, now);
        assert_eq!(missing.status, CERT_STATUS_MISSING);
        assert_eq!(missing.days_left, None);

        let valid = cert_info(&row(Some(&iso(60)), None), dir.path(), 30, now);
        assert_eq!(valid.status, CERT_STATUS_VALID);
        assert_eq!(valid.days_left, Some(60));

        let expiring = cert_info(&row(Some(&iso(10)), None), dir.path(), 30, now);
        assert_eq!(expiring.status, CERT_STATUS_EXPIRING);
        assert_eq!(expiring.days_left, Some(10));

        let expired = cert_info(&row(Some(&iso(-1)), None), dir.path(), 30, now);
        assert_eq!(expired.status, CERT_STATUS_EXPIRED);
        assert_eq!(expired.days_left, Some(-1));

        // 有 last_error 时状态为 error，但保留旧证书的到期信息
        let error = cert_info(&row(Some(&iso(60)), Some("续签失败")), dir.path(), 30, now);
        assert_eq!(error.status, CERT_STATUS_ERROR);
        assert_eq!(error.days_left, Some(60));
        assert_eq!(error.last_error.as_deref(), Some("续签失败"));
    }

    #[test]
    fn cert_info_prefers_cert_file_over_db_column() {
        let dir = tempfile::tempdir().unwrap();
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let certs = cert_dir(dir.path(), "app.example.com");
        std::fs::create_dir_all(&certs).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let params = rcgen::CertificateParams::new(vec!["app.example.com".to_string()]).unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        std::fs::write(certs.join("cert.pem"), pem).unwrap();

        // 数据库里的 not_after 是错的，应被证书文件覆盖
        let info = cert_info(
            &row(Some("2020-01-01T00:00:00Z"), None),
            dir.path(),
            30,
            now,
        );
        assert_eq!(info.san, vec!["app.example.com".to_string()]);
        assert!(info.issuer.is_some());
        assert!(info.serial.is_some());
        assert_ne!(info.status, CERT_STATUS_EXPIRED);
    }
}

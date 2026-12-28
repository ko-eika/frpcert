//! 自定义代理：除「域名管理」自动生成的 HTTPS 代理外，管理员手工维护的 frpc `[[proxies]]`。
//!
//! - 存储单位是完整的 `[[proxies]]` TOML 块（尽量保留原注释），渲染时原样追加到 `frpc.toml`；
//! - 保存前做结构校验（名称 / 类型 / 基本字段）与冲突检查（名称、域名、remotePort）；
//! - 更细的字段校验由 `frpc verify` 在应用配置时兜底；
//! - 名称 `web-<数字>` 保留给「域名管理」生成的受管代理。

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{FromRow, SqlitePool};
use toml::{Table, Value};

use crate::db::now_iso;
use crate::domains::DomainRow;

/// 单块代理配置的体积上限。
pub const MAX_PROXY_BYTES: usize = 32 * 1024;
pub const SUPPORTED_TYPES: &[&str] = &[
    "tcp", "udp", "http", "https", "tcpmux", "stcp", "sudp", "xtcp",
];

/// 受管代理名称：`web-<数字>`（由「域名管理」按域名 ID 生成）。
pub fn is_managed_name(name: &str) -> bool {
    name.strip_prefix("web-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// 校验自定义代理名称：允许为空? 不允许；只允许字母、数字、`_`、`-`、`.`；保留 `web-<数字>`。
pub fn validate_proxy_name(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("代理名称（name）不能为空".into());
    }
    if value.len() > 64 {
        return Err("代理名称过长（最多 64 个字符）".into());
    }
    if !value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(format!(
            "代理名称只能包含字母、数字、下划线、连字符和点：{value}"
        ));
    }
    if is_managed_name(value) {
        return Err(format!(
            "代理名称 {value} 是保留名（web-<数字> 由「域名管理」使用）"
        ));
    }
    Ok(value.to_string())
}

/// 数据库行。
#[derive(Debug, Clone, FromRow)]
pub struct CustomProxy {
    pub id: i64,
    pub name: String,
    pub enabled: i64,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

/// 一个解析、校验后的代理块。
#[derive(Debug, Clone)]
pub struct ParsedProxyBlock {
    pub name: String,
    pub proxy_type: String,
    /// 代理表本身（`proxies[i]`），用于规范化比对与渲染。
    pub value: Table,
    /// 规范化文本：以 `[[proxies]]` 开头（尽量保留原注释）。
    pub block: String,
    /// `customDomains`（小写，去重）。
    pub domains: Vec<String>,
    /// `subdomain`（小写）。
    pub subdomain: Option<String>,
    /// `remotePort`（仅 tcp / udp / tcpmux 有意义）。
    pub remote_port: Option<u16>,
    /// 展示用的后端地址（`localAddr` / `localIP:localPort` / 插件地址）。
    pub local_target: String,
    /// 列表里展示的一行摘要。
    pub summary: String,
}

/// 对前端返回的自定义代理视图。
#[derive(Debug, Clone, Serialize)]
pub struct CustomProxyView {
    pub id: i64,
    pub name: String,
    pub proxy_type: String,
    pub enabled: bool,
    /// 一行摘要，例如 `:7777 → 127.0.0.1:7777` 或 `www.example.com → 127.0.0.1:80`。
    pub summary: String,
    pub local_target: String,
    pub domains: Vec<String>,
    pub remote_port: Option<u16>,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

// ── 解析与校验 ───────────────────────────────────────────────────────

fn string_field(table: &Table, key: &str, label: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("{label} 应为字符串")),
    }
}

fn int_field(table: &Table, key: &str, label: &str) -> Result<Option<i64>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Integer(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("{label} 应为整数")),
    }
}

fn port_field(table: &Table, key: &str, label: &str) -> Result<Option<u16>, String> {
    match int_field(table, key, label)? {
        None => Ok(None),
        Some(value) => u16::try_from(value)
            .ok()
            .filter(|port| *port != 0)
            .map(Some)
            .ok_or_else(|| format!("{label} 应在 1..=65535 之间")),
    }
}

fn domains_field(table: &Table) -> Result<Vec<String>, String> {
    match table.get("customDomains") {
        None => Ok(Vec::new()),
        Some(Value::Array(values)) => {
            let mut domains = Vec::new();
            for value in values {
                let Some(domain) = value.as_str() else {
                    return Err("customDomains 应为字符串数组".into());
                };
                let domain = domain.trim().to_ascii_lowercase();
                if domain.is_empty() {
                    return Err("customDomains 不能包含空字符串".into());
                }
                if !domains.contains(&domain) {
                    domains.push(domain);
                }
            }
            Ok(domains)
        }
        Some(_) => Err("customDomains 应为字符串数组".into()),
    }
}

/// 把候选文本放进文档解析，确认它恰好是一个与 `table` 等价的 `[[proxies]]` 块。
fn block_matches(candidate: &str, expected: &Table) -> bool {
    let Ok(doc) = toml::from_str::<Table>(candidate) else {
        return false;
    };
    if doc.len() != 1 {
        return false;
    }
    let Some(array) = doc.get("proxies").and_then(Value::as_array) else {
        return false;
    };
    array.len() == 1 && array[0].as_table() == Some(expected)
}

/// 把代理表序列化成 `[[proxies]]` 块（不含注释）。
pub fn serialize_proxy_block(table: &Table) -> String {
    let mut doc = Table::new();
    doc.insert(
        "proxies".to_string(),
        Value::Array(vec![Value::Table(table.clone())]),
    );
    toml::to_string(&Value::Table(doc))
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

fn normalize_block(table: &Table, candidate: &str) -> String {
    let trimmed = candidate.trim();
    if block_matches(trimmed, table) {
        return trimmed.to_string();
    }
    serialize_proxy_block(table)
}

fn local_target_of(table: &Table) -> Result<String, String> {
    if let Some(Value::Table(plugin)) = table.get("plugin") {
        if let Some(addr) = string_field(plugin, "localAddr", "plugin.localAddr")?
            && !addr.trim().is_empty()
        {
            return Ok(addr.trim().to_string());
        }
        let plugin_type = string_field(plugin, "type", "plugin.type")?.unwrap_or_default();
        return Ok(format!("plugin {plugin_type}").trim().to_string());
    }
    if let Some(addr) = string_field(table, "localAddr", "localAddr")?
        && !addr.trim().is_empty()
    {
        return Ok(addr.trim().to_string());
    }
    let local_ip = string_field(table, "localIP", "localIP")?.unwrap_or_else(|| "127.0.0.1".into());
    let local_port = port_field(table, "localPort", "localPort")?;
    match local_port {
        Some(port) => Ok(format!("{}:{port}", local_ip.trim())),
        None => Ok(String::new()),
    }
}

fn parse_proxy_table(
    table: &Table,
    candidate_block: &str,
    allow_managed: bool,
) -> Result<ParsedProxyBlock, String> {
    let raw_name =
        string_field(table, "name", "name")?.ok_or_else(|| "缺少代理名称 name".to_string())?;
    let name = if allow_managed && is_managed_name(raw_name.trim()) {
        raw_name.trim().to_string()
    } else {
        validate_proxy_name(&raw_name)?
    };
    let raw_type = string_field(table, "type", "type")?
        .ok_or_else(|| "缺少代理类型 type（例如 tcp / udp / https / tcpmux）".to_string())?;
    let proxy_type = raw_type.trim().to_ascii_lowercase();
    if !SUPPORTED_TYPES.contains(&proxy_type.as_str()) {
        return Err(format!(
            "不支持的代理类型「{raw_type}」；支持：{}",
            SUPPORTED_TYPES.join(" / ")
        ));
    }
    if let Some(Value::Table(plugin)) = table.get("plugin") {
        let plugin_type = string_field(plugin, "type", "plugin.type")?
            .unwrap_or_default()
            .trim()
            .to_string();
        if plugin_type.is_empty() {
            return Err("plugin 缺少 type（例如 https2http / http2https）".into());
        }
        if plugin_type == "https2http" {
            let crt = string_field(plugin, "crtPath", "plugin.crtPath")?.unwrap_or_default();
            let key = string_field(plugin, "keyPath", "plugin.keyPath")?.unwrap_or_default();
            if crt.trim().is_empty() || key.trim().is_empty() {
                return Err("https2http 插件需要 crtPath 和 keyPath（证书与私钥路径）".into());
            }
        }
    } else if table.get("plugin").is_some() {
        return Err("plugin 应为表（[proxies.plugin]）".into());
    }

    let domains = domains_field(table)?;
    let subdomain = string_field(table, "subdomain", "subdomain")?
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    let remote_port = port_field(table, "remotePort", "remotePort")?;
    let _ = port_field(table, "localPort", "localPort")?;
    let target = local_target_of(table)?;

    match proxy_type.as_str() {
        "http" | "https" => {
            if domains.is_empty() && subdomain.is_none() {
                return Err(format!("类型 {proxy_type} 需要 customDomains 或 subdomain"));
            }
        }
        "tcpmux" => {
            if domains.is_empty() && subdomain.is_none() {
                return Err("类型 tcpmux 需要 customDomains 或 subdomain".into());
            }
            let multiplexer = string_field(table, "multiplexer", "multiplexer")?
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if multiplexer.is_empty() {
                return Err("类型 tcpmux 需要 multiplexer（例如 httpconnect）".into());
            }
            if multiplexer != "httpconnect" {
                return Err(format!(
                    "暂不支持 tcpmux 的 multiplexer「{multiplexer}」（目前仅 httpconnect）"
                ));
            }
        }
        "tcp" | "udp" if remote_port.is_none() => {
            return Err(format!(
                "类型 {proxy_type} 需要 remotePort（frps 上的对外端口）"
            ));
        }
        _ => {}
    }
    if table.get("plugin").is_none() && target.is_empty() {
        return Err("缺少后端地址：请填写 localIP + localPort 或 localAddr".into());
    }

    let summary = match proxy_type.as_str() {
        "http" | "https" => {
            let hosts = if !domains.is_empty() {
                domains.join(", ")
            } else {
                subdomain
                    .as_ref()
                    .map(|sub| format!("{sub}.*"))
                    .unwrap_or_default()
            };
            format!("{hosts} → {target}")
        }
        "tcpmux" => {
            let hosts = if !domains.is_empty() {
                domains.join(", ")
            } else {
                subdomain
                    .as_ref()
                    .map(|sub| format!("{sub}.*"))
                    .unwrap_or_default()
            };
            format!("{hosts} · tcpmux → {target}")
        }
        "tcp" | "udp" => format!(
            ":{} → {target}",
            remote_port
                .map(|port| port.to_string())
                .unwrap_or_else(|| "?".into())
        ),
        _ => target.clone(),
    };

    Ok(ParsedProxyBlock {
        name,
        proxy_type,
        value: table.clone(),
        block: normalize_block(table, candidate_block),
        domains,
        subdomain,
        remote_port,
        local_target: target,
        summary,
    })
}

/// 解析并校验一个自定义代理块（可带 `[[proxies]]` 头，也可只写代理字段）。
pub fn parse_proxy_block(content: &str) -> Result<ParsedProxyBlock, String> {
    let raw = content.trim();
    if raw.is_empty() {
        return Err("代理配置不能为空".into());
    }
    if content.len() > MAX_PROXY_BYTES {
        return Err(format!(
            "代理配置过大（{} 字节，上限 {MAX_PROXY_BYTES} 字节）",
            content.len()
        ));
    }
    let doc: Table = toml::from_str(raw).map_err(|err| format!("TOML 语法错误：{err}"))?;
    if doc.contains_key("proxies") {
        if doc.len() != 1 {
            return Err(
                "自定义代理只能包含一个 [[proxies]] 块，不能包含 serverAddr 等全局配置".into(),
            );
        }
        let Some(array) = doc.get("proxies").and_then(Value::as_array) else {
            return Err("proxies 应为 [[proxies]] 数组".into());
        };
        if array.len() != 1 {
            return Err(format!(
                "每个自定义代理只能包含一个 [[proxies]] 块（当前 {} 个）",
                array.len()
            ));
        }
        let table = array[0]
            .as_table()
            .ok_or_else(|| "proxies[0] 应为表".to_string())?;
        return parse_proxy_table(table, raw, false);
    }

    // 明显是整份 frpc.toml 的全局配置时直接给出明确错误。
    const GLOBAL_KEYS: &[&str] = &[
        "serverAddr",
        "serverPort",
        "loginFailExit",
        "user",
        "auth",
        "transport",
        "log",
    ];
    if let Some(key) = doc.keys().find(|key| GLOBAL_KEYS.contains(&key.as_str())) {
        return Err(format!(
            "自定义代理只能包含一个 [[proxies]] 块，不能包含全局配置项「{key}」"
        ));
    }

    // 没写 [[proxies]] 头：当成代理字段体，补头后再解析。
    let candidate = format!("[[proxies]]\n{raw}");
    let doc: Table = toml::from_str(&candidate).map_err(|err| {
        format!("TOML 语法错误：{err}（可写完整 [[proxies]] 块，或只写代理字段）")
    })?;
    if doc.len() != 1 || !doc.contains_key("proxies") {
        return Err("自定义代理只能包含一个 [[proxies]] 块，不能包含 serverAddr 等全局配置".into());
    }
    let Some(array) = doc.get("proxies").and_then(Value::as_array) else {
        return Err("proxies 应为 [[proxies]] 数组".into());
    };
    let table = array
        .first()
        .and_then(Value::as_table)
        .ok_or_else(|| "proxies[0] 应为表".to_string())?;
    parse_proxy_table(table, &candidate, false)
}

/// 按行切出原始文本里的 `[[proxies]]` 块（从块头到下一个块头 / 文本末尾）。
///
/// 紧贴在 `[[proxies]]` 上方的注释行视为该块的说明注释，一并保留在块内。
fn split_raw_proxy_blocks(content: &str) -> Vec<String> {
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let headers: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == "[[proxies]]")
        .map(|(index, _)| index)
        .collect();
    let mut starts: Vec<usize> = Vec::with_capacity(headers.len());
    for header in headers {
        let mut start = header;
        while start > 0 && lines[start - 1].trim().starts_with('#') {
            start -= 1;
        }
        starts.push(start);
    }
    let mut blocks = Vec::with_capacity(starts.len());
    for (index, start_line) in starts.iter().enumerate() {
        let start_byte: usize = lines[..*start_line].iter().map(|line| line.len()).sum();
        let end_byte: usize = match starts.get(index + 1) {
            Some(next_line) => lines[..*next_line].iter().map(|line| line.len()).sum(),
            None => content.len(),
        };
        blocks.push(content[start_byte..end_byte].trim().to_string());
    }
    blocks
}

/// 从整份 `frpc.toml` 解析出的 proxies 数组中提取代理块。
///
/// `allow_managed` 为 true 时接受 `web-<数字>`（受管代理），用于整份配置的反向解析。
pub fn parse_config_proxies(
    content: &str,
    proxies: &[Value],
    allow_managed: bool,
) -> Result<Vec<ParsedProxyBlock>, String> {
    let raw_blocks = split_raw_proxy_blocks(content);
    let aligned: Option<Vec<Table>> = if raw_blocks.len() == proxies.len() {
        let parsed: Option<Vec<Table>> = raw_blocks
            .iter()
            .map(|block| {
                let doc: Table = toml::from_str(block).ok()?;
                if doc.len() != 1 {
                    return None;
                }
                let array = doc.get("proxies")?.as_array()?;
                if array.len() != 1 {
                    return None;
                }
                array[0].as_table().cloned()
            })
            .collect();
        parsed.filter(|tables| {
            tables
                .iter()
                .zip(proxies)
                .all(|(table, value)| value.as_table() == Some(table))
        })
    } else {
        None
    };

    let mut blocks = Vec::with_capacity(proxies.len());
    for (index, value) in proxies.iter().enumerate() {
        let table = value
            .as_table()
            .ok_or_else(|| format!("proxies[{index}] 应为表"))?;
        let candidate = aligned
            .as_ref()
            .map(|_| raw_blocks[index].clone())
            .unwrap_or_else(|| serialize_proxy_block(table));
        let parsed = parse_proxy_table(table, &candidate, allow_managed)
            .map_err(|err| format!("proxies[{index}]：{err}"))?;
        blocks.push(parsed);
    }
    Ok(blocks)
}

// ── 冲突检查 ─────────────────────────────────────────────────────────

/// 域名管理里所有已登记的域名与附加域名（小写）。
pub fn managed_domain_names(rows: &[DomainRow]) -> HashSet<String> {
    let mut set = HashSet::new();
    for row in rows {
        set.insert(row.domain.trim().to_ascii_lowercase());
        for extra in row
            .extra_domains
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            set.insert(extra.to_ascii_lowercase());
        }
    }
    set
}

/// 域名管理当前占用的代理名称集合（每行的实际名称：自定义名称或默认 `web-<id>`）。
pub fn managed_proxy_names(rows: &[DomainRow]) -> HashSet<String> {
    rows.iter()
        .map(crate::domains::effective_proxy_name)
        .collect()
}

/// 该名称是否属于「域名管理」生成的受管代理：`web-<数字>` 或某个域名配置的自定义名称。
pub fn is_managed_proxy(name: &str, domain_proxy_names: &HashSet<String>) -> bool {
    is_managed_name(name) || domain_proxy_names.contains(name)
}

/// 检查一组**启用中**的自定义代理之间、以及与受管域名 / 受管代理名称之间的冲突。
pub fn check_conflicts(
    blocks: &[&ParsedProxyBlock],
    managed_domains: &HashSet<String>,
    domain_proxy_names: &HashSet<String>,
) -> Result<(), String> {
    let mut names: HashMap<&str, ()> = HashMap::new();
    let mut domains: HashMap<&str, &str> = HashMap::new();
    let mut subdomains: HashMap<&str, &str> = HashMap::new();
    let mut ports: HashMap<(&str, u16), &str> = HashMap::new();

    for block in blocks {
        if domain_proxy_names.contains(&block.name) {
            return Err(format!(
                "自定义代理名称「{}」已被「域名管理」中的域名使用；请换一个名称，或先修改对应域名的代理名称",
                block.name
            ));
        }
        if names.insert(block.name.as_str(), ()).is_some() {
            return Err(format!("自定义代理名称重复：{}", block.name));
        }
        for domain in &block.domains {
            if managed_domains.contains(domain.as_str()) {
                return Err(format!(
                    "自定义代理「{}」的域名 {domain} 已被「域名管理」使用；\
                     该域名可直接在「域名管理」里配置（自动签发证书），\
                     或停用/删除域名管理中的对应域名后再使用自定义代理",
                    block.name
                ));
            }
            if let Some(other) = domains.insert(domain.as_str(), block.name.as_str()) {
                return Err(format!(
                    "域名 {domain} 同时出现在自定义代理「{other}」和「{}」中",
                    block.name
                ));
            }
        }
        if let Some(subdomain) = block.subdomain.as_deref()
            && let Some(other) = subdomains.insert(subdomain, block.name.as_str())
        {
            return Err(format!(
                "子域名 subdomain = \"{subdomain}\" 同时出现在自定义代理「{other}」和「{}」中",
                block.name
            ));
        }
        if matches!(block.proxy_type.as_str(), "tcp" | "udp" | "tcpmux")
            && let Some(port) = block.remote_port
        {
            let proto = if block.proxy_type == "udp" {
                "udp"
            } else {
                "tcp"
            };
            if let Some(other) = ports.insert((proto, port), block.name.as_str()) {
                return Err(format!(
                    "remotePort 冲突：{proto}/{port} 同时被自定义代理「{other}」和「{}」使用",
                    block.name
                ));
            }
        }
    }
    Ok(())
}

/// 域名管理新增/修改域名时反过来检查是否与启用中的自定义代理域名冲突。
pub async fn conflict_with_custom_domains(
    pool: &SqlitePool,
    candidate_domains: &[String],
) -> Result<Option<String>, sqlx::Error> {
    let rows = list(pool).await?;
    for row in rows.iter().filter(|row| row.enabled != 0) {
        let Ok(parsed) = parse_proxy_block(&row.content) else {
            continue;
        };
        for domain in candidate_domains {
            let candidate = domain.trim().to_ascii_lowercase();
            if parsed.domains.iter().any(|used| used == &candidate) {
                return Ok(Some(format!(
                    "域名 {candidate} 已被自定义代理「{}」使用；请先到「穿透服务」页调整或删除该自定义代理",
                    row.name
                )));
            }
        }
    }
    Ok(None)
}

// ── 数据库读写 ───────────────────────────────────────────────────────

pub async fn list(pool: &SqlitePool) -> Result<Vec<CustomProxy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name, enabled, content, created_at, updated_at \
         FROM custom_proxies ORDER BY id",
    )
    .fetch_all(pool)
    .await
}

pub async fn get(pool: &SqlitePool, id: i64) -> Result<Option<CustomProxy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name, enabled, content, created_at, updated_at \
         FROM custom_proxies WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn insert(
    pool: &SqlitePool,
    parsed: &ParsedProxyBlock,
    enabled: bool,
) -> Result<CustomProxy, sqlx::Error> {
    let now = now_iso();
    let enabled_int = i64::from(enabled);
    let result = sqlx::query(
        "INSERT INTO custom_proxies (name, enabled, content, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&parsed.name)
    .bind(enabled_int)
    .bind(&parsed.block)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(CustomProxy {
        id: result.last_insert_rowid(),
        name: parsed.name.clone(),
        enabled: enabled_int,
        content: parsed.block.clone(),
        created_at: now.clone(),
        updated_at: now,
    })
}

pub async fn update(
    pool: &SqlitePool,
    id: i64,
    parsed: &ParsedProxyBlock,
    enabled: bool,
) -> Result<CustomProxy, sqlx::Error> {
    let now = now_iso();
    let enabled_int = i64::from(enabled);
    sqlx::query(
        "UPDATE custom_proxies SET name = ?, enabled = ?, content = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&parsed.name)
    .bind(enabled_int)
    .bind(&parsed.block)
    .bind(&now)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(CustomProxy {
        id,
        name: parsed.name.clone(),
        enabled: enabled_int,
        content: parsed.block.clone(),
        created_at: String::new(),
        updated_at: now,
    })
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM custom_proxies WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 从整份 `frpc.toml` 同步自定义代理前的计划（先校验、后落库）。
#[derive(Debug, Default)]
pub struct SyncPlan {
    pub inserts: Vec<ParsedProxyBlock>,
    pub updates: Vec<(i64, ParsedProxyBlock)>,
    pub deletes: Vec<i64>,
    /// 配置里出现、但当前处于停用状态的自定义代理名（只更新内容，不自动启用）。
    pub disabled_present: Vec<String>,
    /// 同步完成后**启用中**的自定义代理（用于冲突检查）。
    pub enabled_after: Vec<ParsedProxyBlock>,
    pub total_after: usize,
}

impl SyncPlan {
    pub fn added(&self) -> usize {
        self.inserts.len()
    }
    pub fn updated(&self) -> usize {
        self.updates.len()
    }
    pub fn removed(&self) -> usize {
        self.deletes.len()
    }
    pub fn changed(&self) -> bool {
        !self.inserts.is_empty() || !self.updates.is_empty() || !self.deletes.is_empty()
    }
}

/// 计算同步计划：
/// - 配置里的块：新名称 → 新增（启用）；已有名称 → 内容有变化才更新（保持原来的启用状态）；
/// - 未出现在配置里的**启用中**自定义代理 → 删除；停用的保留不动。
pub fn plan_sync(rows: &[CustomProxy], blocks: &[ParsedProxyBlock]) -> Result<SyncPlan, String> {
    let mut seen: HashSet<&str> = HashSet::new();
    for block in blocks {
        if !seen.insert(block.name.as_str()) {
            return Err(format!("自定义代理名称重复：{}", block.name));
        }
    }
    let mut existing_parsed: HashMap<i64, Option<ParsedProxyBlock>> = HashMap::new();
    let mut by_name: HashMap<&str, &CustomProxy> = HashMap::new();
    for row in rows {
        existing_parsed.insert(row.id, parse_proxy_block(&row.content).ok());
        by_name.insert(row.name.as_str(), row);
    }

    let mut plan = SyncPlan::default();
    for block in blocks {
        match by_name.get(block.name.as_str()) {
            Some(row) => {
                let same = existing_parsed
                    .get(&row.id)
                    .and_then(|parsed| parsed.as_ref())
                    .is_some_and(|old| old.value == block.value);
                if !same {
                    plan.updates.push((row.id, block.clone()));
                }
                if row.enabled == 0 {
                    plan.disabled_present.push(block.name.clone());
                }
            }
            None => plan.inserts.push(block.clone()),
        }
    }
    for row in rows {
        if row.enabled != 0 && !seen.contains(row.name.as_str()) {
            plan.deletes.push(row.id);
        }
    }

    let deleted: HashSet<i64> = plan.deletes.iter().copied().collect();
    let updated: HashMap<i64, &ParsedProxyBlock> = plan
        .updates
        .iter()
        .map(|(id, block)| (*id, block))
        .collect();
    for row in rows {
        if row.enabled == 0 || deleted.contains(&row.id) {
            continue;
        }
        if let Some(block) = updated.get(&row.id) {
            plan.enabled_after.push((*block).clone());
        } else if let Some(Some(parsed)) = existing_parsed.get(&row.id) {
            plan.enabled_after.push(parsed.clone());
        }
    }
    for block in &plan.inserts {
        plan.enabled_after.push(block.clone());
    }
    plan.total_after = rows.len() + plan.inserts.len() - plan.deletes.len();
    Ok(plan)
}

pub async fn apply_sync_plan(pool: &SqlitePool, plan: &SyncPlan) -> Result<(), sqlx::Error> {
    if !plan.changed() {
        return Ok(());
    }
    let now = now_iso();
    let mut tx = pool.begin().await?;
    for block in &plan.inserts {
        sqlx::query(
            "INSERT INTO custom_proxies (name, enabled, content, created_at, updated_at) \
             VALUES (?, 1, ?, ?, ?)",
        )
        .bind(&block.name)
        .bind(&block.block)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }
    for (id, block) in &plan.updates {
        sqlx::query("UPDATE custom_proxies SET name = ?, content = ?, updated_at = ? WHERE id = ?")
            .bind(&block.name)
            .bind(&block.block)
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for id in &plan.deletes {
        sqlx::query("DELETE FROM custom_proxies WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

// ── 视图 ─────────────────────────────────────────────────────────────

pub fn view(row: &CustomProxy) -> CustomProxyView {
    match parse_proxy_block(&row.content) {
        Ok(parsed) => CustomProxyView {
            id: row.id,
            name: row.name.clone(),
            proxy_type: parsed.proxy_type,
            enabled: row.enabled != 0,
            summary: parsed.summary,
            local_target: parsed.local_target,
            domains: parsed.domains,
            remote_port: parsed.remote_port,
            content: row.content.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        },
        Err(err) => CustomProxyView {
            id: row.id,
            name: row.name.clone(),
            proxy_type: "unknown".into(),
            enabled: row.enabled != 0,
            summary: format!("配置无法解析：{err}"),
            local_target: String::new(),
            domains: Vec::new(),
            remote_port: None,
            content: row.content.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
        },
    }
}

pub fn views(rows: &[CustomProxy]) -> Vec<CustomProxyView> {
    rows.iter().map(view).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = r#"## 我的世界
[[proxies]]
name = "evo.mc"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25565
"#;

    const HTTPS_PLUGIN: &str = r#"## 飞牛EOV2
[[proxies]]
name = "evo"
type = "https"
customDomains = ["www.koeika.cn"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:80"
crtPath = "/app/frp/cert/koeika.cn.pem"
keyPath = "/app/frp/cert/koeika.cn.key"
hostHeaderRewrite = "127.0.0.1"
requestHeaders.set.x-from-where = "frp"
"#;

    const TCPMUX: &str = r#"[[proxies]]
name = "evo.ssh"
type = "tcpmux"
multiplexer = "httpconnect"
customDomains = ["eika.evo.ssh"]
localIP = "127.0.0.1"
localPort = 22
"#;

    #[test]
    fn parses_tcp_proxy_and_keeps_comments() {
        let parsed = parse_proxy_block(TCP).unwrap();
        assert_eq!(parsed.name, "evo.mc");
        assert_eq!(parsed.proxy_type, "tcp");
        assert_eq!(parsed.remote_port, Some(25565));
        assert_eq!(parsed.local_target, "127.0.0.1:25565");
        assert_eq!(parsed.summary, ":25565 → 127.0.0.1:25565");
        assert!(
            parsed.block.starts_with("## 我的世界\n[[proxies]]"),
            "{}",
            parsed.block
        );
        // 规范化后的块可以再次解析出同样的表
        assert!(block_matches(&parsed.block, &parsed.value));
    }

    #[test]
    fn parses_https_plugin_with_nested_headers() {
        let parsed = parse_proxy_block(HTTPS_PLUGIN).unwrap();
        assert_eq!(parsed.name, "evo");
        assert_eq!(parsed.proxy_type, "https");
        assert_eq!(parsed.domains, vec!["www.koeika.cn".to_string()]);
        assert_eq!(parsed.local_target, "127.0.0.1:80");
        assert_eq!(parsed.summary, "www.koeika.cn → 127.0.0.1:80");
        // requestHeaders.set.x-from-where 作为嵌套表写入并保留
        let plugin = parsed
            .value
            .get("plugin")
            .and_then(Value::as_table)
            .unwrap();
        let headers = plugin
            .get("requestHeaders")
            .and_then(Value::as_table)
            .and_then(|t| t.get("set"))
            .and_then(Value::as_table)
            .unwrap();
        assert_eq!(
            headers.get("x-from-where").and_then(Value::as_str),
            Some("frp")
        );
        assert!(
            parsed
                .block
                .contains("requestHeaders.set.x-from-where = \"frp\""),
            "{}",
            parsed.block
        );
    }

    #[test]
    fn parses_tcpmux_and_allows_body_without_header() {
        let parsed = parse_proxy_block(TCPMUX).unwrap();
        assert_eq!(parsed.proxy_type, "tcpmux");
        assert_eq!(parsed.summary, "eika.evo.ssh · tcpmux → 127.0.0.1:22");

        let body = "name = \"web\"\ntype = \"udp\"\nlocalIP = \"127.0.0.1\"\nlocalPort = 5353\nremotePort = 5353\n";
        let parsed = parse_proxy_block(body).unwrap();
        assert!(
            parsed.block.starts_with("[[proxies]]\n"),
            "{}",
            parsed.block
        );
        assert_eq!(parsed.proxy_type, "udp");
        assert_eq!(parsed.remote_port, Some(5353));
    }

    #[test]
    fn serializes_blocks_for_fallback() {
        let parsed = parse_proxy_block(HTTPS_PLUGIN).unwrap();
        let serialized = serialize_proxy_block(&parsed.value);
        assert!(serialized.starts_with("[[proxies]]"), "{serialized}");
        assert!(serialized.contains("[proxies.plugin]"), "{serialized}");
        let reparsed = parse_proxy_block(&serialized).unwrap();
        assert_eq!(reparsed.value, parsed.value);
    }

    #[test]
    fn rejects_invalid_blocks_with_chinese_errors() {
        let cases: [(&str, &str); 18] = [
            ("", "不能为空"),
            ("[[proxies]]\nname = ", "TOML 语法错误"),
            ("serverAddr = \"frps.example.com\"\n", "只能包含"),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 1\n[[proxies]]\nname = \"y\"\ntype = \"tcp\"\nlocalPort = 2\nremotePort = 2\n",
                "只能包含一个",
            ),
            ("[[proxies]]\ntype = \"tcp\"\n", "缺少代理名称"),
            ("[[proxies]]\nname = \"web-3\"\ntype = \"tcp\"\n", "保留名"),
            (
                "[[proxies]]\nname = \"bad name\"\ntype = \"tcp\"\n",
                "代理名称只能",
            ),
            ("[[proxies]]\nname = \"x\"\n", "缺少代理类型"),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"ftp\"\n",
                "不支持的代理类型",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcp\"\nlocalPort = 22\n",
                "需要 remotePort",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcp\"\nremotePort = 70000\n",
                "remotePort 应在",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"udp\"\nremotePort = 7000\n",
                "缺少后端地址",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"https\"\nlocalAddr = \"127.0.0.1:80\"\n",
                "需要 customDomains",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcpmux\"\ncustomDomains = [\"a.example.com\"]\nlocalPort = 22\nremotePort = 7000\n",
                "需要 multiplexer",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcpmux\"\nmultiplexer = \"other\"\ncustomDomains = [\"a.example.com\"]\nlocalPort = 22\nremotePort = 7000\n",
                "仅 httpconnect",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"https\"\ncustomDomains = [\"a.example.com\"]\nlocalPort = 80\n[proxies.plugin]\ntype = \"https2http\"\nlocalAddr = \"127.0.0.1:80\"\n",
                "crtPath",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"https\"\ncustomDomains = 1\nlocalPort = 80\n",
                "customDomains 应为字符串数组",
            ),
            (
                "[[proxies]]\nname = \"x\"\ntype = \"tcp\"\nremotePort = 7000\n",
                "缺少后端地址",
            ),
        ];
        for (content, expected) in cases {
            let err = match parse_proxy_block(content) {
                Ok(_) => panic!("应拒绝：{content}"),
                Err(err) => err,
            };
            assert!(err.contains(expected), "content={content:?} err={err:?}");
        }
        let too_large = format!(
            "[[proxies]]\nname = \"x\"\n# {}",
            "a".repeat(MAX_PROXY_BYTES)
        );
        let err = parse_proxy_block(&too_large).unwrap_err();
        assert!(err.contains("代理配置过大"), "{err}");
    }

    #[test]
    fn conflict_checks_cover_names_domains_ports_and_managed_domains() {
        let tcp = parse_proxy_block(TCP).unwrap();
        let https = parse_proxy_block(HTTPS_PLUGIN).unwrap();
        let tcpmux = parse_proxy_block(TCPMUX).unwrap();
        let managed: HashSet<String> = ["www.koeika.cn".to_string()].into_iter().collect();

        // 域名与域名管理冲突
        let err = check_conflicts(&[&tcp, &https], &managed, &HashSet::new()).unwrap_err();
        assert!(
            err.contains("www.koeika.cn") && err.contains("域名管理"),
            "{err}"
        );
        assert!(check_conflicts(&[&tcp, &https], &HashSet::new(), &HashSet::new()).is_ok());
        assert!(check_conflicts(&[&tcp, &tcpmux], &managed, &HashSet::new()).is_ok());

        // 名称重复
        let dup_name = parse_proxy_block(
            "[[proxies]]\nname = \"evo.mc\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25566\n",
        )
        .unwrap();
        let err =
            check_conflicts(&[&tcp, &dup_name], &HashSet::new(), &HashSet::new()).unwrap_err();
        assert!(err.contains("名称重复"), "{err}");

        // remotePort 冲突
        let dup_port = parse_proxy_block(
            "[[proxies]]\nname = \"other\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25565\n",
        )
        .unwrap();
        let err =
            check_conflicts(&[&tcp, &dup_port], &HashSet::new(), &HashSet::new()).unwrap_err();
        assert!(err.contains("tcp/25565"), "{err}");
        // tcp 与 udp 同端口不冲突
        let udp_same_port = parse_proxy_block(
            "[[proxies]]\nname = \"other\"\ntype = \"udp\"\nlocalPort = 1\nremotePort = 25565\n",
        )
        .unwrap();
        assert!(check_conflicts(&[&tcp, &udp_same_port], &HashSet::new(), &HashSet::new()).is_ok());

        // customDomains 重复
        let dup_domain = parse_proxy_block(
            "[[proxies]]\nname = \"other\"\ntype = \"https\"\ncustomDomains = [\"www.koeika.cn\"]\nlocalAddr = \"127.0.0.1:81\"\n",
        )
        .unwrap();
        let err =
            check_conflicts(&[&https, &dup_domain], &HashSet::new(), &HashSet::new()).unwrap_err();
        assert!(
            err.contains("www.koeika.cn") && err.contains("同时出现"),
            "{err}"
        );

        // 与域名管理的自定义代理名称冲突
        let domain_proxy_names: HashSet<String> = ["evo.mc".to_string()].into_iter().collect();
        let err = check_conflicts(&[&tcp], &HashSet::new(), &domain_proxy_names).unwrap_err();
        assert!(err.contains("evo.mc") && err.contains("域名管理"), "{err}");
        // web-<数字> 仍按受管名称保留
        let web_named = parse_config_proxies(
            "[[proxies]]\nname = \"web-9\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25560\n",
            &[toml::from_str::<toml::Value>(
                "name = \"web-9\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25560\n",
            )
            .unwrap()],
            true,
        )
        .unwrap();
        assert_eq!(web_named[0].name, "web-9");
    }

    #[test]
    fn config_proxy_extraction_preserves_raw_blocks_and_allows_managed_names() {
        let content = r#"serverAddr = "frps.example.com"

[[proxies]]
name = "web-1"
type = "https"
customDomains = ["app.example.com"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8080"
crtPath = "/data/certs/app.example.com/fullchain.pem"
keyPath = "/data/certs/app.example.com/privkey.pem"

# 自定义注释
[[proxies]]
name = "minecraft"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25565
"#;
        let doc: Table = toml::from_str(content).unwrap();
        let proxies = doc.get("proxies").and_then(Value::as_array).unwrap();
        let blocks = parse_config_proxies(content, proxies, true).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].name, "web-1");
        assert!(is_managed_name(&blocks[0].name));
        assert_eq!(blocks[1].name, "minecraft");
        assert!(
            blocks[1].block.starts_with("# 自定义注释\n[[proxies]]"),
            "{}",
            blocks[1].block
        );
        // 不允许受管名称时（单块编辑）应报保留名
        let err = parse_proxy_block(&blocks[0].block).unwrap_err();
        assert!(err.contains("保留名"), "{err}");
        // 不允许受管名称解析整份配置时，web-1 也会被拒绝
        let err = parse_config_proxies(content, proxies, false).unwrap_err();
        assert!(
            err.contains("proxies[0]") && err.contains("保留名"),
            "{err}"
        );
    }

    #[test]
    fn sync_plan_adds_updates_deletes_and_keeps_disabled() {
        let now = "2026-01-01T00:00:00Z".to_string();
        let rows = vec![
            CustomProxy {
                id: 1,
                name: "keep".into(),
                enabled: 1,
                content: TCP.replace("evo.mc", "keep"),
                created_at: now.clone(),
                updated_at: now.clone(),
            },
            CustomProxy {
                id: 2,
                name: "gone".into(),
                enabled: 1,
                content: "[[proxies]]\nname = \"gone\"\ntype = \"tcp\"\nlocalPort = 23\nremotePort = 2222\n".into(),
                created_at: now.clone(),
                updated_at: now.clone(),
            },
            CustomProxy {
                id: 3,
                name: "paused".into(),
                enabled: 0,
                content: "[[proxies]]\nname = \"paused\"\ntype = \"tcp\"\nlocalPort = 24\nremotePort = 2223\n".into(),
                created_at: now.clone(),
                updated_at: now.clone(),
            },
        ];
        let keep = parse_proxy_block(
            "[[proxies]]\nname = \"keep\"\ntype = \"tcp\"\nlocalIP = \"127.0.0.1\"\nlocalPort = 25565\nremotePort = 25566\n",
        )
        .unwrap();
        let added = parse_proxy_block(
            "[[proxies]]\nname = \"added\"\ntype = \"udp\"\nlocalIP = \"127.0.0.1\"\nlocalPort = 53\nremotePort = 53\n",
        )
        .unwrap();
        let paused = parse_proxy_block(
            "[[proxies]]\nname = \"paused\"\ntype = \"tcp\"\nlocalPort = 24\nremotePort = 2223\n",
        )
        .unwrap();
        // 让 keep 的旧内容与新内容不同（端口变了）
        let plan = plan_sync(&rows, &[keep.clone(), added.clone(), paused.clone()]).unwrap();
        assert_eq!(plan.added(), 1);
        assert_eq!(plan.updated(), 1, "keep 内容变化；paused 内容相同");
        assert_eq!(plan.removed(), 1, "gone 不在配置里 → 删除");
        assert_eq!(plan.disabled_present, vec!["paused".to_string()]);
        assert_eq!(plan.total_after, 3);
        let enabled_names: HashSet<&str> = plan
            .enabled_after
            .iter()
            .map(|block| block.name.as_str())
            .collect();
        assert!(enabled_names.contains("keep"));
        assert!(enabled_names.contains("added"));
        assert!(!enabled_names.contains("paused"));
        assert!(!enabled_names.contains("gone"));

        // 重复名称
        let err = plan_sync(&rows, &[keep.clone(), keep]).unwrap_err();
        assert!(err.contains("名称重复"), "{err}");
    }
}

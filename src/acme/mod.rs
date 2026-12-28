//! 证书签发抽象。
//!
//! Let's Encrypt + DNS-01：DNS 解析服务商可以是阿里云云解析或腾讯云 DNSPod
//! （见 [`alidns::AliyunDns`] / [`dnspod::TencentDns`]，都实现 [`DnsChallenge`]）。
//! 上层只依赖 [`CertProvider`] 与 [`DnsChallenge`]，以后加更多 DNS 服务商不需要改调用方。

pub mod alidns;
pub mod certfile;
pub mod dns01;
pub mod dnspod;
pub mod instant;

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CertError {
    #[error("域名不合法：{0}")]
    InvalidDomain(String),
    #[error("阿里云 DNS 操作失败：{0}")]
    Dns(#[from] alidns::AlidnsError),
    #[error("腾讯云 DNSPod 操作失败：{0}")]
    TencentDns(#[from] dnspod::DnspodError),
    #[error("DNS 解析服务商不可用：{0}")]
    DnsUnavailable(String),
    #[error("DNS 记录传播超时：{0}")]
    PropagationTimeout(String),
    #[error("ACME 失败：{0}")]
    Acme(#[from] instant_acme::Error),
    #[error("证书生成失败：{0}")]
    Crypto(String),
    #[error("证书落盘失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// 自动签发 DNS-01 时使用的 DNS 解析服务商。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DnsProviderKind {
    /// 阿里云云解析（alidns）。
    Aliyun,
    /// 腾讯云 DNSPod。
    Tencent,
}

impl DnsProviderKind {
    /// 从数据库 / API 里的字符串解析（未知值回落到阿里云，调用方应先校验）。
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tencent" | "tencentcloud" | "dnspod" | "tx" => Self::Tencent,
            _ => Self::Aliyun,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Aliyun => "aliyun",
            Self::Tencent => "tencent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Aliyun => "阿里云云解析",
            Self::Tencent => "腾讯云 DNSPod",
        }
    }
}

/// 已写入 DNS 服务的 DNS-01 TXT 记录（与具体服务商无关的定位信息）。
#[derive(Debug, Clone)]
pub struct PresentedRecord {
    pub identifier: String,
    pub fqdn: String,
    pub value: String,
    /// 托管主域名，如 `example.com`。
    pub zone: String,
    pub record_id: String,
    pub provider: DnsProviderKind,
}

/// DNS-01 记录操作抽象：写入 / 清理 TXT 记录并返回清理定位信息。
#[async_trait]
pub trait DnsChallenge: Send + Sync {
    fn kind(&self) -> DnsProviderKind;

    /// 为 `identifier`（可含泛域名）写入值为 `value` 的 `_acme-challenge` TXT 记录。
    async fn present(&self, identifier: &str, value: &str) -> Result<PresentedRecord, CertError>;

    /// 删除 [`present`](Self::present) 写入的记录。
    async fn cleanup(&self, record: &PresentedRecord) -> Result<(), CertError>;
}

/// 一次签发/续签请求。
#[derive(Debug, Clone)]
pub struct IssueRequest {
    /// 主域名：证书 SAN 的第一个名字，也是证书目录名。
    pub domain: String,
    /// 附加 SAN，可含泛域名（如 `*.example.com`）。
    pub extra_domains: Vec<String>,
    /// 证书输出目录，例如 `/data/certs/<domain>`。
    pub out_dir: PathBuf,
    /// 使用 Let's Encrypt staging 环境。
    pub staging: bool,
    /// ACME 账户联系邮箱（可选）。
    pub email: Option<String>,
    /// 等待 DNS-01 记录在权威 NS 可见的最长时间。
    pub propagation_timeout: Duration,
    /// 使用哪个 DNS 解析服务商完成 DNS-01。
    pub dns_provider: DnsProviderKind,
}

/// 签发成功后的证书元信息（从落盘的证书解析得到，不含私钥内容）。
#[derive(Debug, Clone)]
pub struct IssuedCert {
    pub not_before: DateTime<Utc>,
    pub not_after: DateTime<Utc>,
    pub issuer: String,
    pub serial: String,
    pub sans: Vec<String>,
    pub fullchain: PathBuf,
    pub privkey: PathBuf,
    pub cert: PathBuf,
    pub chain: PathBuf,
}

#[async_trait]
pub trait CertProvider: Send + Sync {
    /// 签发（或强制重签）一张证书并原子写入 `req.out_dir`。
    ///
    /// 失败时不修改已有证书文件。
    async fn issue(&self, req: &IssueRequest) -> Result<IssuedCert, CertError>;
}

/// 规范化并校验域名列表：主域名在前，附加 SAN 在后；小写、去重。
///
/// `extra` 的每一项都可以是用逗号分隔的多个域名。
pub fn normalize_names(domain: &str, extra: &[String]) -> Result<Vec<String>, CertError> {
    let mut names = vec![normalize_domain(domain, false)?];
    for item in extra {
        for part in item.split(',') {
            if part.trim().is_empty() {
                continue;
            }
            let name = normalize_domain(part, true)?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Ok(names)
}

/// 校验单个域名：只允许小写化后的合法 DNS 名，不含协议、端口、路径；泛域名仅在 `allow_wildcard` 时放行。
pub fn normalize_domain(input: &str, allow_wildcard: bool) -> Result<String, CertError> {
    let lowered = input.trim().trim_end_matches('.').to_ascii_lowercase();
    let (wildcard, host) = match lowered.strip_prefix("*.") {
        Some(rest) => (true, rest),
        None => (false, lowered.as_str()),
    };
    if wildcard && !allow_wildcard {
        return Err(CertError::InvalidDomain(format!(
            "主域名不能是泛域名：{input}"
        )));
    }
    if host.is_empty() || host.len() > 253 {
        return Err(CertError::InvalidDomain(format!("长度不合法：{input}")));
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return Err(CertError::InvalidDomain(format!(
            "至少需要两级域名：{input}"
        )));
    }
    for label in &labels {
        let valid = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !valid {
            return Err(CertError::InvalidDomain(format!(
                "包含非法字符或标签不合法：{input}"
            )));
        }
    }
    Ok(if wildcard {
        format!("*.{host}")
    } else {
        host.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_domains_and_lowercases() {
        assert_eq!(
            normalize_domain(" App.Example.COM. ", false).unwrap(),
            "app.example.com"
        );
        assert_eq!(
            normalize_domain("a-b.xn--fiqs8s.cn", false).unwrap(),
            "a-b.xn--fiqs8s.cn"
        );
    }

    #[test]
    fn wildcard_only_allowed_for_extra_domains() {
        assert_eq!(
            normalize_domain("*.example.com", true).unwrap(),
            "*.example.com"
        );
        assert!(normalize_domain("*.example.com", false).is_err());
    }

    #[test]
    fn rejects_non_dns_inputs() {
        for bad in [
            "",
            "example",
            "https://app.example.com",
            "app.example.com/path",
            "app.example.com:443",
            "-bad.example.com",
            "bad-.example.com",
            "a..example.com",
            "app.exa mple.com",
            "app.exa\tmple.com",
            "app.*.example.com",
            "app_1.example.com",
        ] {
            assert!(
                normalize_domain(bad, true).is_err(),
                "should reject {bad:?}"
            );
        }
        let too_long = format!("{}.com", "a".repeat(64));
        assert!(normalize_domain(&too_long, false).is_err());
        let too_long = format!("{}.com", vec!["a"; 130].join("."));
        assert!(normalize_domain(&too_long, false).is_err());
    }

    #[test]
    fn normalize_names_keeps_primary_first_and_dedupes() {
        let extra = vec![
            "*.example.com, app.example.com".to_string(),
            "  ".to_string(),
            "b.example.com".to_string(),
        ];
        assert_eq!(
            normalize_names("app.example.com", &extra).unwrap(),
            vec!["app.example.com", "*.example.com", "b.example.com"]
        );
    }
}

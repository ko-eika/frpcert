//! 阿里云云解析（alidns，API 版本 2015-01-09）客户端。
//!
//! 只实现 ACME DNS-01 需要的最小集合：解析托管主域名、增删查 TXT 记录。
//! 鉴权用阿里云 RPC 签名（HMAC-SHA1）；AK/SK 只从环境变量读取，不落库、不打日志。

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Client;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha1::Sha1;
use thiserror::Error;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};
use uuid::Uuid;

use super::{CertError, DnsChallenge, DnsProviderKind, PresentedRecord};

/// ACME DNS-01 固定的主机记录前缀。
pub const ACME_CHALLENGE_LABEL: &str = "_acme-challenge";

const API_VERSION: &str = "2015-01-09";
const DEFAULT_ENDPOINT: &str = "https://alidns.aliyuncs.com/";
const TXT_TTL: u32 = 600;
const PAGE_SIZE: u32 = 500;
const MAX_PAGES: u32 = 10;

#[derive(Debug, Error)]
pub enum AlidnsError {
    #[error("阿里云 API 错误 {code}：{message}{}", .request_id.as_deref().map(|id| format!("（RequestId: {id}）")).unwrap_or_default())]
    Api {
        code: String,
        message: String,
        request_id: Option<String>,
    },
    #[error("请求阿里云 API 失败：{0}")]
    Http(#[from] reqwest::Error),
    #[error("解析阿里云 API 响应失败：{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0} 找不到对应的托管主域名，请确认该域名已接入阿里云云解析且 AK 有 DNS 权限")]
    ZoneNotFound(String),
    #[error("{0}")]
    Invalid(String),
}

/// 一条记录在阿里云侧的定位：托管主域名（`DomainName`）+ 主机记录（`RR`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordLocation {
    /// 托管主域名，如 `example.com`。
    pub zone: String,
    /// 主机记录，如 `_acme-challenge.app`。
    pub rr: String,
}

impl RecordLocation {
    pub fn fqdn(&self) -> String {
        format!("{}.{}", self.rr, self.zone)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DnsRecord {
    #[serde(rename = "RecordId")]
    pub record_id: String,
    #[serde(rename = "RR")]
    pub rr: String,
    #[serde(rename = "Type")]
    pub record_type: String,
    #[serde(rename = "Value")]
    pub value: String,
    #[serde(rename = "Status")]
    pub status: String,
    #[serde(rename = "DomainName")]
    pub domain_name: String,
    #[serde(rename = "TTL")]
    pub ttl: Option<u32>,
}

/// 阿里云 RPC 签名的百分号编码：只保留 RFC3986 的非保留字符，其余按 UTF-8 字节编码成大写 `%XX`。
pub fn percent_encode(input: &str) -> String {
    const UNRESERVED: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~";
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        if UNRESERVED.contains(&byte) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_digit(byte >> 4));
            out.push(hex_digit(byte & 0x0f));
        }
    }
    out
}

fn hex_digit(nibble: u8) -> char {
    char::from_digit(nibble as u32, 16)
        .expect("nibble 一定在 0..=15")
        .to_ascii_uppercase()
}

/// 规范化查询串：按参数名（ASCII）升序，键值都做百分号编码，用 `&` 和 `=` 连接。
pub fn canonical_query(params: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = params.iter().collect();
    sorted.sort_by(|a, b| {
        a.0.as_bytes()
            .cmp(b.0.as_bytes())
            .then_with(|| a.1.as_bytes().cmp(b.1.as_bytes()))
    });
    sorted
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// 待签字符串：`METHOD&%2F&percentEncode(规范化查询串)`。
pub fn string_to_sign(method: &str, params: &[(String, String)]) -> String {
    format!(
        "{method}&{}&{}",
        percent_encode("/"),
        percent_encode(&canonical_query(params))
    )
}

/// RPC 签名：`Base64(HMAC-SHA1(AccessKeySecret + "&", 待签字符串))`。
pub fn sign_rpc(method: &str, access_key_secret: &str, params: &[(String, String)]) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(format!("{access_key_secret}&").as_bytes())
        .expect("HMAC 接受任意长度的密钥");
    mac.update(string_to_sign(method, params).as_bytes());
    let tag = mac.finalize().into_bytes();
    BASE64.encode(&tag[..])
}

/// DNS-01 记录名：`_acme-challenge.<去掉泛域名前缀的域名>`。
pub fn challenge_fqdn(identifier: &str) -> String {
    let lowered = identifier.trim().trim_end_matches('.').to_ascii_lowercase();
    let base = lowered.strip_prefix("*.").unwrap_or(lowered.as_str());
    format!("{ACME_CHALLENGE_LABEL}.{base}")
}

/// 从长到短枚举 `fqdn` 可能的托管主域名（至少两级），用于 `GetMainDomainName` 不可用时逐级探测。
pub fn zone_candidates(fqdn: &str) -> Vec<String> {
    let labels: Vec<&str> = fqdn.split('.').collect();
    if labels.len() < 3 {
        return Vec::new();
    }
    (1..labels.len() - 1)
        .map(|i| labels[i..].join("."))
        .collect()
}

/// 从完整记录名里切出主机记录：`a.b.example.com` 在 zone `example.com` 下得到 `a.b`。
pub fn split_rr(fqdn: &str, zone: &str) -> String {
    fqdn.strip_suffix(zone)
        .and_then(|prefix| prefix.strip_suffix('.'))
        .unwrap_or(fqdn)
        .to_string()
}

fn is_not_exist(code: &str) -> bool {
    let code = code.to_ascii_lowercase();
    code.contains("noexist") || code.contains("notexist")
}

fn common_params(action: &str, access_key_id: &str) -> Vec<(String, String)> {
    vec![
        ("AccessKeyId".into(), access_key_id.into()),
        ("Action".into(), action.into()),
        ("Format".into(), "JSON".into()),
        ("SignatureMethod".into(), "HMAC-SHA1".into()),
        ("SignatureNonce".into(), Uuid::new_v4().to_string()),
        ("SignatureVersion".into(), "1.0".into()),
        (
            "Timestamp".into(),
            Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        ),
        ("Version".into(), API_VERSION.into()),
    ]
}

#[derive(Deserialize)]
struct ApiErrorBody {
    #[serde(rename = "Code")]
    code: Option<String>,
    #[serde(rename = "Message")]
    message: Option<String>,
    #[serde(rename = "RequestId")]
    request_id: Option<String>,
}

fn parse_api_error(status: u16, body: &str) -> AlidnsError {
    let fallback = || AlidnsError::Api {
        code: format!("HTTP {status}"),
        message: body.trim().chars().take(300).collect(),
        request_id: None,
    };
    match serde_json::from_str::<ApiErrorBody>(body) {
        Ok(err) => AlidnsError::Api {
            code: err.code.unwrap_or_else(|| format!("HTTP {status}")),
            message: err.message.unwrap_or_else(|| body.trim().to_string()),
            request_id: err.request_id,
        },
        Err(_) => fallback(),
    }
}

#[derive(Deserialize)]
struct AddRecordResp {
    #[serde(rename = "RecordId")]
    record_id: String,
}

#[derive(Deserialize)]
struct DeleteRecordResp {
    #[serde(rename = "RequestId", default)]
    _request_id: Option<String>,
}

#[derive(Deserialize)]
struct DescribeRecordsResp {
    #[serde(rename = "TotalCount", default)]
    total_count: u64,
    #[serde(rename = "DomainRecords")]
    domain_records: Option<RecordsWrapper>,
}

#[derive(Deserialize)]
struct RecordsWrapper {
    #[serde(rename = "Record", default)]
    record: Vec<DnsRecord>,
}

#[derive(Deserialize)]
struct MainDomainResp {
    /// 文档返回字段是 `DomainName`；兼容旧版/个别环境返回的 `MainDomainName`。
    #[serde(rename = "DomainName", alias = "MainDomainName")]
    domain_name: String,
    #[serde(rename = "RR")]
    rr: String,
}

#[derive(Clone)]
pub struct AliyunDns {
    access_key_id: String,
    access_key_secret: String,
    endpoint: String,
    http: Client,
    /// 托管主域名解析缓存：完整记录名 -> 定位。
    zone_cache: Arc<Mutex<HashMap<String, RecordLocation>>>,
}

impl fmt::Debug for AliyunDns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AliyunDns")
            .field("access_key_id", &"<redacted>")
            .field("access_key_secret", &"<redacted>")
            .field("endpoint", &self.endpoint)
            .finish()
    }
}

impl AliyunDns {
    pub fn new(
        access_key_id: impl Into<String>,
        access_key_secret: impl Into<String>,
    ) -> Result<Self, AlidnsError> {
        crate::init_crypto();
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        Ok(Self {
            access_key_id: access_key_id.into(),
            access_key_secret: access_key_secret.into(),
            endpoint: DEFAULT_ENDPOINT.to_string(),
            http,
            zone_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// 从环境变量 `ALI_KEY` / `ALI_SECRET` 读取 RAM 访问密钥。
    pub fn from_env() -> Result<Self, AlidnsError> {
        let key = std::env::var("ALI_KEY")
            .map_err(|_| AlidnsError::Invalid("缺少环境变量 ALI_KEY".into()))?;
        let secret = std::env::var("ALI_SECRET")
            .map_err(|_| AlidnsError::Invalid("缺少环境变量 ALI_SECRET".into()))?;
        if key.trim().is_empty() || secret.trim().is_empty() {
            return Err(AlidnsError::Invalid("ALI_KEY / ALI_SECRET 不能为空".into()));
        }
        Self::new(key.trim(), secret.trim())
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    async fn call<T: DeserializeOwned>(
        &self,
        action: &str,
        mut params: Vec<(String, String)>,
    ) -> Result<T, AlidnsError> {
        params.extend(common_params(action, &self.access_key_id));
        let signature = sign_rpc("GET", &self.access_key_secret, &params);
        let url = format!(
            "{}?{}&Signature={}",
            self.endpoint,
            canonical_query(&params),
            percent_encode(&signature)
        );
        debug!(action, "调用阿里云 DNS API");
        let response = self.http.get(&url).send().await?;
        let status = response.status();
        let body = response.text().await?;
        if !status.is_success() {
            return Err(parse_api_error(status.as_u16(), &body));
        }
        Ok(serde_json::from_str(&body)?)
    }

    async fn describe_records(
        &self,
        zone: &str,
        rr_keyword: Option<&str>,
        page: u32,
    ) -> Result<DescribeRecordsResp, AlidnsError> {
        let mut params = vec![
            ("DomainName".into(), zone.into()),
            ("PageNumber".into(), page.to_string()),
            ("PageSize".into(), PAGE_SIZE.to_string()),
        ];
        if let Some(rr) = rr_keyword {
            params.push(("RRKeyWord".into(), rr.into()));
            params.push(("Type".into(), "TXT".into()));
        }
        self.call("DescribeDomainRecords", params).await
    }

    async fn main_domain(&self, fqdn: &str) -> Result<RecordLocation, AlidnsError> {
        let resp: MainDomainResp = self
            .call(
                "GetMainDomainName",
                vec![("InputString".into(), fqdn.into())],
            )
            .await?;
        Ok(RecordLocation {
            zone: resp.domain_name,
            rr: resp.rr,
        })
    }

    async fn probe_location(&self, fqdn: &str) -> Result<RecordLocation, AlidnsError> {
        for zone in zone_candidates(fqdn) {
            match self.describe_records(&zone, None, 1).await {
                Ok(_) => {
                    return Ok(RecordLocation {
                        rr: split_rr(fqdn, &zone),
                        zone,
                    });
                }
                Err(AlidnsError::Api { code, .. }) if is_not_exist(&code) => continue,
                Err(err) => return Err(err),
            }
        }
        Err(AlidnsError::ZoneNotFound(fqdn.to_string()))
    }

    /// 解析完整记录名对应的托管主域名和主机记录。
    ///
    /// 优先用 `GetMainDomainName`；该接口不可用（RAM 权限不足等）时逐级探测。
    pub async fn resolve_location(&self, fqdn: &str) -> Result<RecordLocation, AlidnsError> {
        if let Some(hit) = self.zone_cache.lock().await.get(fqdn) {
            return Ok(hit.clone());
        }
        let location = match self.main_domain(fqdn).await {
            Ok(location) => location,
            Err(err) => {
                warn!(%fqdn, error = %err, "GetMainDomainName 不可用，改为逐级探测托管主域名");
                self.probe_location(fqdn).await?
            }
        };
        info!(%fqdn, zone = %location.zone, rr = %location.rr, "已解析托管主域名");
        self.zone_cache
            .lock()
            .await
            .insert(fqdn.to_string(), location.clone());
        Ok(location)
    }

    /// 列出该定位下的全部 TXT 记录（`RRKeyWord` 是模糊匹配，这里再做一次精确过滤）。
    pub async fn list_txt(&self, location: &RecordLocation) -> Result<Vec<DnsRecord>, AlidnsError> {
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let resp = self
                .describe_records(&location.zone, Some(&location.rr), page)
                .await?;
            if let Some(wrapper) = resp.domain_records {
                out.extend(wrapper.record.into_iter().filter(|record| {
                    record.rr.eq_ignore_ascii_case(&location.rr)
                        && record.record_type.eq_ignore_ascii_case("TXT")
                }));
            }
            if resp.total_count <= u64::from(page) * u64::from(PAGE_SIZE) {
                break;
            }
        }
        Ok(out)
    }

    pub async fn add_txt(
        &self,
        location: &RecordLocation,
        value: &str,
    ) -> Result<String, AlidnsError> {
        let resp: AddRecordResp = self
            .call(
                "AddDomainRecord",
                vec![
                    ("DomainName".into(), location.zone.clone()),
                    ("RR".into(), location.rr.clone()),
                    ("Type".into(), "TXT".into()),
                    ("Value".into(), value.into()),
                    ("TTL".into(), TXT_TTL.to_string()),
                ],
            )
            .await?;
        Ok(resp.record_id)
    }

    pub async fn delete_record(&self, record_id: &str) -> Result<(), AlidnsError> {
        let _: DeleteRecordResp = self
            .call(
                "DeleteDomainRecord",
                vec![("RecordId".into(), record_id.into())],
            )
            .await?;
        Ok(())
    }

    /// 为 `identifier`（可含泛域名）写入 DNS-01 TXT 记录。
    pub async fn present(
        &self,
        identifier: &str,
        value: &str,
    ) -> Result<PresentedRecord, AlidnsError> {
        let fqdn = challenge_fqdn(identifier);
        let location = self.resolve_location(&fqdn).await?;
        // 上次异常退出可能留下同名同值的记录：复用它，避免重复堆积。
        if let Some(existing) = self
            .list_txt(&location)
            .await?
            .into_iter()
            .find(|record| record.value == value)
        {
            warn!(%fqdn, record_id = %existing.record_id, "发现残留的同值 TXT 记录，直接复用");
            return Ok(PresentedRecord {
                identifier: identifier.to_string(),
                fqdn,
                value: value.to_string(),
                zone: location.zone.clone(),
                record_id: existing.record_id,
                provider: DnsProviderKind::Aliyun,
            });
        }
        let record_id = self.add_txt(&location, value).await?;
        info!(%fqdn, %record_id, zone = %location.zone, "已添加 TXT 记录");
        Ok(PresentedRecord {
            identifier: identifier.to_string(),
            fqdn,
            value: value.to_string(),
            zone: location.zone.clone(),
            record_id,
            provider: DnsProviderKind::Aliyun,
        })
    }

    /// 删除 [`present`](Self::present) 写入的记录。
    pub async fn cleanup(&self, record: &PresentedRecord) -> Result<(), AlidnsError> {
        self.delete_record(&record.record_id).await?;
        info!(fqdn = %record.fqdn, record_id = %record.record_id, "已删除 TXT 记录");
        Ok(())
    }

    /// 记录是否仍在云解析里（用于清理失败后的补偿检查）。
    pub async fn record_exists(&self, record: &PresentedRecord) -> Result<bool, AlidnsError> {
        let location = RecordLocation {
            zone: record.zone.clone(),
            rr: split_rr(&record.fqdn, &record.zone),
        };
        Ok(self
            .list_txt(&location)
            .await?
            .iter()
            .any(|item| item.record_id == record.record_id))
    }
}

#[async_trait]
impl DnsChallenge for AliyunDns {
    fn kind(&self) -> DnsProviderKind {
        DnsProviderKind::Aliyun
    }

    async fn present(&self, identifier: &str, value: &str) -> Result<PresentedRecord, CertError> {
        Ok(AliyunDns::present(self, identifier, value).await?)
    }

    async fn cleanup(&self, record: &PresentedRecord) -> Result<(), CertError> {
        Ok(AliyunDns::cleanup(self, record).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn percent_encode_keeps_only_unreserved_characters() {
        assert_eq!(percent_encode("aA0-_.~"), "aA0-_.~");
        assert_eq!(percent_encode("a b"), "a%20b");
        assert_eq!(percent_encode("*"), "%2A");
        assert_eq!(percent_encode("/"), "%2F");
        assert_eq!(percent_encode("a+b=c&d"), "a%2Bb%3Dc%26d");
        assert_eq!(percent_encode("中"), "%E4%B8%AD");
        assert_eq!(percent_encode(""), "");
    }

    #[test]
    fn canonical_query_sorts_by_key_then_encodes() {
        let p = params(&[("b", "2"), ("a", "1 2"), ("A", "x/y"), ("a", "0")]);
        assert_eq!(canonical_query(&p), "A=x%2Fy&a=0&a=1%202&b=2");
    }

    /// 固定向量：参数与密钥取阿里云文档示例的形态，
    /// 期望的规范化查询串、待签字符串和签名由独立的 Python 实现算出（hmac + urllib.parse.quote）。
    #[test]
    fn rpc_signature_matches_reference_vector() {
        let p = params(&[
            ("Format", "JSON"),
            ("Version", "2015-01-09"),
            ("AccessKeyId", "testid"),
            ("SignatureMethod", "HMAC-SHA1"),
            ("Timestamp", "2016-02-23T12:46:24Z"),
            ("SignatureVersion", "1.0"),
            ("SignatureNonce", "9182c009-2c8a-4d15-8b6d-4d2b8a1e9b6f"),
            ("Action", "DescribeDomainRecords"),
            ("DomainName", "example.com"),
        ]);
        assert_eq!(
            canonical_query(&p),
            concat!(
                "AccessKeyId=testid&Action=DescribeDomainRecords&DomainName=example.com",
                "&Format=JSON&SignatureMethod=HMAC-SHA1",
                "&SignatureNonce=9182c009-2c8a-4d15-8b6d-4d2b8a1e9b6f",
                "&SignatureVersion=1.0&Timestamp=2016-02-23T12%3A46%3A24Z&Version=2015-01-09",
            )
        );
        assert_eq!(
            string_to_sign("GET", &p),
            concat!(
                "GET&%2F&AccessKeyId%3Dtestid%26Action%3DDescribeDomainRecords",
                "%26DomainName%3Dexample.com%26Format%3DJSON%26SignatureMethod%3DHMAC-SHA1",
                "%26SignatureNonce%3D9182c009-2c8a-4d15-8b6d-4d2b8a1e9b6f",
                "%26SignatureVersion%3D1.0%26Timestamp%3D2016-02-23T12%253A46%253A24Z",
                "%26Version%3D2015-01-09",
            )
        );
        assert_eq!(
            sign_rpc("GET", "testsecret", &p),
            "K3hNeRBUbqBz8BcXS5BZzsh2eg4="
        );
    }

    #[test]
    fn challenge_fqdn_strips_wildcard_and_lowercases() {
        assert_eq!(
            challenge_fqdn("app.example.com"),
            "_acme-challenge.app.example.com"
        );
        assert_eq!(challenge_fqdn("example.com"), "_acme-challenge.example.com");
        assert_eq!(
            challenge_fqdn("*.example.com"),
            "_acme-challenge.example.com"
        );
        assert_eq!(
            challenge_fqdn("*.App.Example.COM."),
            "_acme-challenge.app.example.com"
        );
    }

    #[test]
    fn zone_candidates_go_from_longest_to_shortest() {
        assert_eq!(
            zone_candidates("_acme-challenge.app.example.com"),
            vec!["app.example.com", "example.com"]
        );
        assert_eq!(
            zone_candidates("_acme-challenge.example.com"),
            vec!["example.com"]
        );
        assert_eq!(
            zone_candidates("_acme-challenge.a.b.example.com.cn"),
            vec![
                "a.b.example.com.cn",
                "b.example.com.cn",
                "example.com.cn",
                "com.cn"
            ]
        );
        assert!(zone_candidates("example.com").is_empty());
    }

    #[test]
    fn split_rr_extracts_host_record() {
        assert_eq!(
            split_rr("_acme-challenge.app.example.com", "example.com"),
            "_acme-challenge.app"
        );
        assert_eq!(
            split_rr("_acme-challenge.example.com", "example.com"),
            "_acme-challenge"
        );
        assert_eq!(split_rr("example.com", "example.com"), "example.com");
    }

    #[test]
    fn not_exist_codes_are_recognized() {
        assert!(is_not_exist("InvalidDomainName.NoExist"));
        assert!(is_not_exist("DomainNotExists"));
        assert!(!is_not_exist("SignatureDoesNotMatch"));
        assert!(!is_not_exist("Forbidden"));
    }

    #[test]
    fn api_error_is_parsed_from_body() {
        let err = parse_api_error(
            400,
            r#"{"RequestId":"req-1","Code":"InvalidDomainName.NoExist","Message":"域名不存在"}"#,
        );
        match err {
            AlidnsError::Api {
                code,
                message,
                request_id,
            } => {
                assert_eq!(code, "InvalidDomainName.NoExist");
                assert_eq!(message, "域名不存在");
                assert_eq!(request_id.as_deref(), Some("req-1"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(matches!(
            parse_api_error(502, "<html>bad gateway</html>"),
            AlidnsError::Api { .. }
        ));
    }

    #[test]
    fn main_domain_response_accepts_documented_field() {
        let resp: MainDomainResp = serde_json::from_str(
            r#"{"RequestId":"r","RR":"_acme-challenge.app","DomainName":"koeika.cn","DomainLevel":2}"#,
        )
        .unwrap();
        assert_eq!(resp.domain_name, "koeika.cn");
        assert_eq!(resp.rr, "_acme-challenge.app");
        // 旧字段名也能解析
        let legacy: MainDomainResp =
            serde_json::from_str(r#"{"MainDomainName":"example.com","RR":"_acme-challenge"}"#)
                .unwrap();
        assert_eq!(legacy.domain_name, "example.com");
    }

    #[test]
    fn debug_never_prints_secrets() {
        let dns = AliyunDns::new("LTAI-secret-id", "super-secret").unwrap();
        let rendered = format!("{dns:?}");
        assert!(!rendered.contains("secret-id"));
        assert!(!rendered.contains("super-secret"));
    }
}

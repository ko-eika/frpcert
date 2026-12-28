//! 腾讯云 API v3（TC3-HMAC-SHA256）通用客户端。
//!
//! 供 DNSPod DNS-01 与证书部署（CDN / CLB）共用；密钥只从环境变量读取，不落库、不打日志。
//! 签名实现见腾讯云文档「签名方法 v3」：`POST` + JSON 请求体，`content-type;host` 参与签名。

use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tracing::debug;

const CONTENT_TYPE: &str = "application/json; charset=utf-8";

#[derive(Debug, Error)]
pub enum TencentError {
    #[error("腾讯云 API 错误 {code}：{message}{}", .request_id.as_deref().map(|id| format!("（RequestId: {id}）")).unwrap_or_default())]
    Api {
        code: String,
        message: String,
        request_id: Option<String>,
    },
    #[error("请求腾讯云 API 失败：{0}")]
    Http(#[from] reqwest::Error),
    #[error("解析腾讯云 API 响应失败：{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(String),
}

/// 小写十六进制 SHA-256。
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// HMAC-SHA256（任意长度密钥）。
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC 接受任意长度密钥");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

/// 规范化请求串：`POST` + `/` + 空查询串 + 规范化头部 + 签名头部 + 载荷哈希。
pub fn canonical_request(host: &str, payload: &str) -> String {
    let canonical_headers = format!("content-type:{CONTENT_TYPE}\nhost:{host}\n");
    format!(
        "POST\n/\n\n{canonical_headers}\ncontent-type;host\n{}",
        sha256_hex(payload.as_bytes())
    )
}

/// 待签字符串：`TC3-HMAC-SHA256\n<timestamp>\n<date>/<service>/tc3_request\n<canonical_request_sha256>`。
pub fn string_to_sign(timestamp: i64, service: &str, date: &str, canonical: &str) -> String {
    format!(
        "TC3-HMAC-SHA256\n{timestamp}\n{date}/{service}/tc3_request\n{}",
        sha256_hex(canonical.as_bytes())
    )
}

/// 计算 `Authorization` 头（返回 `(Authorization, date)`）。
pub fn authorization(
    secret_id: &str,
    secret_key: &str,
    service: &str,
    host: &str,
    payload: &str,
    timestamp: i64,
) -> (String, String) {
    let date = DateTime::<Utc>::from_timestamp(timestamp, 0)
        .map(|time| time.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let canonical = canonical_request(host, payload);
    let to_sign = string_to_sign(timestamp, service, &date, &canonical);
    let secret_date = hmac_sha256(format!("TC3{secret_key}").as_bytes(), date.as_bytes());
    let secret_service = hmac_sha256(&secret_date, service.as_bytes());
    let secret_signing = hmac_sha256(&secret_service, b"tc3_request");
    let signature = hmac_sha256(&secret_signing, to_sign.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let auth = format!(
        "TC3-HMAC-SHA256 Credential={secret_id}/{date}/{service}/tc3_request, \
         SignedHeaders=content-type;host, Signature={signature}"
    );
    (auth, date)
}

/// 腾讯云 API 客户端。`service` 如 `dnspod` / `cdn` / `clb`，`version` 如 `2021-03-23`。
#[derive(Clone)]
pub struct TencentClient {
    secret_id: String,
    secret_key: String,
    endpoint: String,
    host: String,
    service: String,
    version: String,
    region: String,
    http: Client,
}

impl fmt::Debug for TencentClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TencentClient")
            .field("secret_id", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .field("endpoint", &self.endpoint)
            .field("service", &self.service)
            .field("version", &self.version)
            .field("region", &self.region)
            .finish()
    }
}

impl TencentClient {
    pub fn new(
        secret_id: impl Into<String>,
        secret_key: impl Into<String>,
        service: impl Into<String>,
        version: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Result<Self, TencentError> {
        crate::init_crypto();
        let endpoint = endpoint.into().trim_end_matches('/').to_string();
        let host = host_of(&endpoint)?;
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        let secret_id = secret_id.into().trim().to_string();
        let secret_key = secret_key.into().trim().to_string();
        if secret_id.is_empty() || secret_key.is_empty() {
            return Err(TencentError::Invalid(
                "腾讯云 SecretId / SecretKey 不能为空".into(),
            ));
        }
        Ok(Self {
            secret_id,
            secret_key,
            endpoint,
            host,
            service: service.into(),
            version: version.into(),
            region: String::new(),
            http,
        })
    }

    pub fn with_region(mut self, region: impl Into<String>) -> Self {
        self.region = region.into().trim().to_string();
        self
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Result<Self, TencentError> {
        let endpoint = endpoint.into().trim_end_matches('/').to_string();
        self.host = host_of(&endpoint)?;
        self.endpoint = endpoint;
        Ok(self)
    }

    /// 调用一个腾讯云 API 动作，返回 `Response` 对象（已剥离外层 `Response` 包装）。
    pub async fn call(&self, action: &str, payload: &Value) -> Result<Value, TencentError> {
        let body = payload.to_string();
        let timestamp = Utc::now().timestamp();
        let (auth, _date) = authorization(
            &self.secret_id,
            &self.secret_key,
            &self.service,
            &self.host,
            &body,
            timestamp,
        );
        let url = format!("{}/", self.endpoint);
        debug!(action, service = %self.service, "调用腾讯云 API");
        let mut request = self
            .http
            .post(&url)
            .header("Authorization", auth)
            .header("Content-Type", CONTENT_TYPE)
            .header("Host", &self.host)
            .header("X-TC-Action", action)
            .header("X-TC-Timestamp", timestamp.to_string())
            .header("X-TC-Version", &self.version);
        if !self.region.is_empty() {
            request = request.header("X-TC-Region", &self.region);
        }
        let response = request.body(body).send().await?;
        let status = response.status();
        let text = response.text().await?;
        let parsed: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(err) => {
                if !status.is_success() {
                    return Err(TencentError::Api {
                        code: format!("HTTP {status}"),
                        message: text.trim().chars().take(300).collect(),
                        request_id: None,
                    });
                }
                return Err(err.into());
            }
        };
        let response_obj = parsed.get("Response").cloned().unwrap_or(Value::Null);
        let request_id = response_obj
            .get("RequestId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(error) = response_obj.get("Error") {
            return Err(TencentError::Api {
                code: error
                    .get("Code")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string(),
                message: error
                    .get("Message")
                    .and_then(Value::as_str)
                    .unwrap_or("未知错误")
                    .to_string(),
                request_id,
            });
        }
        if !status.is_success() {
            return Err(TencentError::Api {
                code: format!("HTTP {status}"),
                message: text.trim().chars().take(300).collect(),
                request_id,
            });
        }
        Ok(response_obj)
    }
}

fn host_of(endpoint: &str) -> Result<String, TencentError> {
    let url = reqwest::Url::parse(endpoint)
        .map_err(|err| TencentError::Invalid(format!("腾讯云 API 地址不合法：{err}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(TencentError::Invalid(
            "腾讯云 API 地址必须是 http/https".into(),
        ));
    }
    url.host_str()
        .map(str::to_string)
        .ok_or_else(|| TencentError::Invalid("腾讯云 API 地址缺少主机名".into()))
}

/// 从环境变量读取密钥构造客户端（`TENCENT_SECRET_ID` / `TENCENT_SECRET_KEY`）。
pub fn client_from_env(
    service: &str,
    version: &str,
    endpoint: &str,
) -> Result<TencentClient, TencentError> {
    let id = std::env::var("TENCENT_SECRET_ID")
        .map_err(|_| TencentError::Invalid("缺少环境变量 TENCENT_SECRET_ID".into()))?;
    let key = std::env::var("TENCENT_SECRET_KEY")
        .map_err(|_| TencentError::Invalid("缺少环境变量 TENCENT_SECRET_KEY".into()))?;
    TencentClient::new(id, key, service, version, endpoint)
}

pub fn error_json(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定向量：由独立的 Python（hmac + hashlib）按 TC3 文档实现算出。
    #[test]
    fn tc3_authorization_matches_reference_vector() {
        let payload = r#"{"Domain":"example.com"}"#;
        let canonical = canonical_request("dnspod.tencentcloudapi.com", payload);
        assert_eq!(
            canonical,
            concat!(
                "POST\n/\n\ncontent-type:application/json; charset=utf-8\n",
                "host:dnspod.tencentcloudapi.com\n\ncontent-type;host\n",
                "a29f72dc6ea1d96e576baa90b7c0dd3446f0d256c59fd3a2b97a9a275ffd2a31"
            )
        );
        assert_eq!(
            string_to_sign(1_700_000_000, "dnspod", "2023-11-14", &canonical),
            concat!(
                "TC3-HMAC-SHA256\n1700000000\n2023-11-14/dnspod/tc3_request\n",
                "7fa1d689f10362e6f66fb34010903078e4801fe8bde8c40ad5ac1e9acc028830"
            )
        );
        let (auth, date) = authorization(
            "AKIDtest",
            "testsecretkey",
            "dnspod",
            "dnspod.tencentcloudapi.com",
            payload,
            1_700_000_000,
        );
        assert_eq!(date, "2023-11-14");
        assert_eq!(
            auth,
            concat!(
                "TC3-HMAC-SHA256 Credential=AKIDtest/2023-11-14/dnspod/tc3_request, ",
                "SignedHeaders=content-type;host, ",
                "Signature=7affd772341366c7d24087999775c2d247a9dfd40a0836fef7721d31fd72aeb5"
            )
        );
    }

    #[test]
    fn debug_never_prints_secrets() {
        let client = TencentClient::new(
            "AKID-secret-id",
            "super-secret-key",
            "dnspod",
            "2021-03-23",
            "https://dnspod.tencentcloudapi.com",
        )
        .unwrap();
        let rendered = format!("{client:?}");
        assert!(!rendered.contains("secret-id"));
        assert!(!rendered.contains("super-secret-key"));
    }

    #[test]
    fn rejects_bad_endpoint() {
        assert!(TencentClient::new("a", "b", "cdn", "2018-06-06", "ftp://x").is_err());
        assert!(
            TencentClient::new(
                " ",
                "b",
                "cdn",
                "2018-06-06",
                "https://cdn.tencentcloudapi.com"
            )
            .is_err()
        );
    }
}

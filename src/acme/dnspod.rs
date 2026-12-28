//! 腾讯云 DNSPod（API 2021-03-23）DNS-01 记录客户端。
//!
//! 只实现 ACME DNS-01 需要的最小集合：探测托管域名、增删查 TXT 记录。
//! 鉴权用腾讯云 API v3（见 [`crate::tencent`]）；密钥只从环境变量读取，不落库、不打日志。

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use super::alidns::{challenge_fqdn, split_rr, zone_candidates};
use super::{CertError, DnsChallenge, DnsProviderKind, PresentedRecord};
use crate::tencent::{TencentClient, TencentError};

const DEFAULT_ENDPOINT: &str = "https://dnspod.tencentcloudapi.com";
const SERVICE: &str = "dnspod";
const VERSION: &str = "2021-03-23";
const TXT_TTL: u32 = 600;
const RECORD_LINE: &str = "默认";
const LIST_LIMIT: u32 = 3000;

#[derive(Debug, Error)]
pub enum DnspodError {
    #[error("{0}")]
    Tencent(#[from] TencentError),
    #[error("{0} 找不到对应的托管域名（DNSPod），请确认该域名已接入腾讯云 DNSPod 且密钥有 DNS 权限")]
    ZoneNotFound(String),
}

#[derive(Clone)]
pub struct TencentDns {
    client: TencentClient,
    /// 完整记录名 -> 托管域名缓存。
    zone_cache: Arc<Mutex<HashMap<String, String>>>,
}

impl fmt::Debug for TencentDns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TencentDns")
            .field("client", &self.client)
            .finish()
    }
}

fn is_not_found(err: &TencentError) -> bool {
    match err {
        TencentError::Api { code, .. } => {
            let code = code.to_ascii_lowercase();
            code.contains("notexist")
                || code.contains("nodata")
                || code.contains("notfound")
                || code.contains("resourcenotfound")
        }
        _ => false,
    }
}

fn id_value(raw: &str) -> Value {
    match raw.parse::<u64>() {
        Ok(id) => json!(id),
        Err(_) => json!(raw),
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

impl TencentDns {
    pub fn new(
        secret_id: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, DnspodError> {
        let client = TencentClient::new(secret_id, secret_key, SERVICE, VERSION, DEFAULT_ENDPOINT)?;
        Ok(Self {
            client,
            zone_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// 从环境变量 `TENCENT_SECRET_ID` / `TENCENT_SECRET_KEY` 读取密钥。
    pub fn from_env() -> Result<Self, DnspodError> {
        let client = crate::tencent::client_from_env(SERVICE, VERSION, DEFAULT_ENDPOINT)?;
        Ok(Self {
            client,
            zone_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// 指向自定义端点（测试用本地 mock）。
    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Result<Self, DnspodError> {
        self.client = self.client.with_endpoint(endpoint)?;
        Ok(self)
    }

    async fn call(&self, action: &str, payload: &Value) -> Result<Value, DnspodError> {
        debug!(action, "调用腾讯云 DNSPod API");
        Ok(self.client.call(action, payload).await?)
    }

    /// 逐级探测托管域名：对每个候选调用 `DescribeDomain`，不存在的跳过。
    async fn resolve_zone(&self, fqdn: &str) -> Result<String, DnspodError> {
        if let Some(hit) = self.zone_cache.lock().await.get(fqdn) {
            return Ok(hit.clone());
        }
        for zone in zone_candidates(fqdn) {
            match self
                .call("DescribeDomain", &json!({ "Domain": zone }))
                .await
            {
                Ok(_) => {
                    info!(%fqdn, %zone, "已解析 DNSPod 托管域名");
                    self.zone_cache
                        .lock()
                        .await
                        .insert(fqdn.to_string(), zone.clone());
                    return Ok(zone);
                }
                Err(DnspodError::Tencent(err)) if is_not_found(&err) => continue,
                Err(err) => return Err(err),
            }
        }
        Err(DnspodError::ZoneNotFound(fqdn.to_string()))
    }

    async fn list_txt(&self, zone: &str, rr: &str) -> Result<Vec<(String, String)>, DnspodError> {
        let resp = self
            .call(
                "DescribeRecordList",
                &json!({
                    "Domain": zone,
                    "Subdomain": rr,
                    "RecordType": "TXT",
                    "Offset": 0,
                    "Limit": LIST_LIMIT,
                }),
            )
            .await?;
        let mut out = Vec::new();
        if let Some(records) = resp.get("RecordList").and_then(Value::as_array) {
            for record in records {
                let name = record.get("Name").and_then(Value::as_str).unwrap_or("");
                let record_type = record.get("Type").and_then(Value::as_str).unwrap_or("");
                if !name.eq_ignore_ascii_case(rr) || !record_type.eq_ignore_ascii_case("TXT") {
                    continue;
                }
                let id = record
                    .get("RecordId")
                    .map(value_to_string)
                    .unwrap_or_default();
                let value = record
                    .get("Value")
                    .map(value_to_string)
                    .unwrap_or_default();
                out.push((id, value));
            }
        }
        Ok(out)
    }

    /// 为 `identifier`（可含泛域名）写入 DNS-01 TXT 记录（同名同值残留记录直接复用）。
    pub async fn present(
        &self,
        identifier: &str,
        value: &str,
    ) -> Result<PresentedRecord, DnspodError> {
        let fqdn = challenge_fqdn(identifier);
        let zone = self.resolve_zone(&fqdn).await?;
        let rr = split_rr(&fqdn, &zone);
        if let Some((record_id, _)) = self
            .list_txt(&zone, &rr)
            .await?
            .into_iter()
            .find(|(_, existing)| existing == value)
        {
            warn!(%fqdn, record_id = %record_id, "发现残留的同值 TXT 记录，直接复用");
            return Ok(PresentedRecord {
                identifier: identifier.to_string(),
                fqdn,
                value: value.to_string(),
                zone,
                record_id,
                provider: DnsProviderKind::Tencent,
            });
        }
        let resp = self
            .call(
                "CreateRecord",
                &json!({
                    "Domain": zone,
                    "SubDomain": rr,
                    "RecordType": "TXT",
                    "RecordLine": RECORD_LINE,
                    "Value": value,
                    "TTL": TXT_TTL,
                }),
            )
            .await?;
        let record_id = resp
            .get("RecordId")
            .map(value_to_string)
            .ok_or_else(|| DnspodError::Tencent(TencentError::Invalid("CreateRecord 响应缺少 RecordId".into())))?;
        info!(%fqdn, %record_id, %zone, "已添加 TXT 记录（DNSPod）");
        Ok(PresentedRecord {
            identifier: identifier.to_string(),
            fqdn,
            value: value.to_string(),
            zone,
            record_id,
            provider: DnsProviderKind::Tencent,
        })
    }

    /// 删除 [`present`](Self::present) 写入的记录。
    pub async fn cleanup(&self, record: &PresentedRecord) -> Result<(), DnspodError> {
        self.call(
            "DeleteRecord",
            &json!({
                "Domain": record.zone,
                "RecordId": id_value(&record.record_id),
            }),
        )
        .await?;
        info!(fqdn = %record.fqdn, record_id = %record.record_id, "已删除 TXT 记录（DNSPod）");
        Ok(())
    }
}

#[async_trait]
impl DnsChallenge for TencentDns {
    fn kind(&self) -> DnsProviderKind {
        DnsProviderKind::Tencent
    }

    async fn present(&self, identifier: &str, value: &str) -> Result<PresentedRecord, CertError> {
        Ok(TencentDns::present(self, identifier, value).await?)
    }

    async fn cleanup(&self, record: &PresentedRecord) -> Result<(), CertError> {
        Ok(TencentDns::cleanup(self, record).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_codes_are_recognized() {
        assert!(is_not_found(&TencentError::Api {
            code: "ResourceNotFound.NoDataOfRecord".into(),
            message: String::new(),
            request_id: None,
        }));
        assert!(is_not_found(&TencentError::Api {
            code: "InvalidParameterValue.DomainNotExist".into(),
            message: String::new(),
            request_id: None,
        }));
        assert!(!is_not_found(&TencentError::Api {
            code: "AuthFailure.SignatureFailure".into(),
            message: String::new(),
            request_id: None,
        }));
    }

    #[test]
    fn record_ids_are_sent_as_numbers_when_possible() {
        assert_eq!(id_value("12345"), json!(12345));
        assert_eq!(id_value("abc"), json!("abc"));
        assert_eq!(value_to_string(&json!(12345)), "12345");
        assert_eq!(value_to_string(&json!("txt")), "txt");
    }

    #[test]
    fn debug_never_prints_secrets() {
        let dns = TencentDns::new("AKID-secret-id", "super-secret-key").unwrap();
        let rendered = format!("{dns:?}");
        assert!(!rendered.contains("secret-id"));
        assert!(!rendered.contains("super-secret-key"));
    }
}

//! 阿里云证书部署客户端：CDN（`SetCdnDomainSSLCertificate`）与 SLB（上传证书 + 绑定监听）。
//!
//! 复用阿里云 RPC 签名（HMAC-SHA1，见 [`crate::acme::alidns`] 的签名函数）。
//! 密钥只从环境变量读取，不落库、不打日志。

use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde_json::Value;
use thiserror::Error;
use tracing::debug;
use uuid::Uuid;

use crate::acme::alidns::{canonical_query, percent_encode, sign_rpc};

const CDN_ENDPOINT: &str = "https://cdn.aliyuncs.com/";
const SLB_ENDPOINT: &str = "https://slb.aliyuncs.com/";
const CDN_VERSION: &str = "2018-05-10";
const SLB_VERSION: &str = "2014-05-15";

#[derive(Debug, Error)]
pub enum AliyunDeployError {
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
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone)]
pub struct AliyunDeployer {
    access_key_id: String,
    access_key_secret: String,
    cdn_endpoint: String,
    slb_endpoint: String,
    http: Client,
}

impl std::fmt::Debug for AliyunDeployer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AliyunDeployer")
            .field("access_key_id", &"<redacted>")
            .field("access_key_secret", &"<redacted>")
            .field("cdn_endpoint", &self.cdn_endpoint)
            .field("slb_endpoint", &self.slb_endpoint)
            .finish()
    }
}

fn parse_error(status: u16, body: &str) -> AliyunDeployError {
    let fallback = || AliyunDeployError::Api {
        code: format!("HTTP {status}"),
        message: body.trim().chars().take(300).collect(),
        request_id: None,
    };
    match serde_json::from_str::<Value>(body) {
        Ok(value) => {
            let code = value.get("Code").and_then(Value::as_str);
            let message = value.get("Message").and_then(Value::as_str);
            match (code, message) {
                (Some(code), message) => AliyunDeployError::Api {
                    code: code.to_string(),
                    message: message
                        .unwrap_or("未知错误")
                        .to_string(),
                    request_id: value
                        .get("RequestId")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                },
                _ => fallback(),
            }
        }
        Err(_) => fallback(),
    }
}

impl AliyunDeployer {
    pub fn new(
        access_key_id: impl Into<String>,
        access_key_secret: impl Into<String>,
    ) -> Result<Self, AliyunDeployError> {
        crate::init_crypto();
        let key_id = access_key_id.into().trim().to_string();
        let key_secret = access_key_secret.into().trim().to_string();
        if key_id.is_empty() || key_secret.is_empty() {
            return Err(AliyunDeployError::Invalid(
                "阿里云 AccessKey 不能为空".into(),
            ));
        }
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        Ok(Self {
            access_key_id: key_id,
            access_key_secret: key_secret,
            cdn_endpoint: CDN_ENDPOINT.to_string(),
            slb_endpoint: SLB_ENDPOINT.to_string(),
            http,
        })
    }

    /// 指向自定义端点（测试用本地 mock）。
    pub fn with_endpoints(mut self, cdn: impl Into<String>, slb: impl Into<String>) -> Self {
        self.cdn_endpoint = cdn.into();
        self.slb_endpoint = slb.into();
        self
    }

    async fn call(
        &self,
        endpoint: &str,
        version: &str,
        action: &str,
        params: Vec<(String, String)>,
    ) -> Result<Value, AliyunDeployError> {
        let mut params = params;
        params.extend([
            ("AccessKeyId".to_string(), self.access_key_id.clone()),
            ("Action".to_string(), action.to_string()),
            ("Format".to_string(), "JSON".to_string()),
            ("SignatureMethod".to_string(), "HMAC-SHA1".to_string()),
            ("SignatureNonce".to_string(), Uuid::new_v4().to_string()),
            ("SignatureVersion".to_string(), "1.0".to_string()),
            (
                "Timestamp".to_string(),
                Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            ),
            ("Version".to_string(), version.to_string()),
        ]);
        let signature = sign_rpc("GET", &self.access_key_secret, &params);
        let url = format!(
            "{}?{}&Signature={}",
            endpoint,
            canonical_query(&params),
            percent_encode(&signature)
        );
        debug!(action, "调用阿里云证书部署 API");
        let response = self.http.get(&url).send().await?;
        let status = response.status();
        let body = response.text().await?;
        let parsed: Value = match serde_json::from_str(&body) {
            Ok(value) => value,
            Err(err) => {
                if !status.is_success() {
                    return Err(parse_error(status.as_u16(), &body));
                }
                return Err(err.into());
            }
        };
        // 阿里云部分接口即使 HTTP 200 也会在响应体里返回 Code / Message
        if let Some(code) = parsed.get("Code").and_then(Value::as_str) {
            return Err(AliyunDeployError::Api {
                code: code.to_string(),
                message: parsed
                    .get("Message")
                    .and_then(Value::as_str)
                    .unwrap_or("未知错误")
                    .to_string(),
                request_id: parsed
                    .get("RequestId")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
        if !status.is_success() {
            return Err(parse_error(status.as_u16(), &body));
        }
        Ok(parsed)
    }

    /// 更新阿里云 CDN 加速域名证书（`SetCdnDomainSSLCertificate`）。
    pub async fn deploy_cdn(
        &self,
        cdn_domain: &str,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, AliyunDeployError> {
        let cert_name = format!(
            "{}-{}",
            cdn_domain.replace('*', "wildcard"),
            Utc::now().format("%Y%m%d%H%M%S")
        );
        // 用新版 `SetCdnDomainSSLCertificate`（SSLProtocol / SSLPub / SSLPri），
        // 与 RAM 权限点 `cdn:SetCdnDomainSSLCertificate` 一一对应；
        // 旧版 `SetDomainServerCertificate` 的参数名不同（ServerCertificateStatus 等），不要混用。
        self.call(
            &self.cdn_endpoint,
            CDN_VERSION,
            "SetCdnDomainSSLCertificate",
            vec![
                ("DomainName".into(), cdn_domain.to_string()),
                ("CertName".into(), cert_name),
                ("CertType".into(), "upload".into()),
                ("SSLPub".into(), cert_pem.to_string()),
                ("SSLPri".into(), key_pem.to_string()),
                ("SSLProtocol".into(), "on".into()),
            ],
        )
        .await?;
        Ok(format!("CDN 证书已更新（{cdn_domain}）"))
    }

    /// 上传证书到阿里云 SLB 并绑定到指定 HTTPS 监听端口。
    pub async fn deploy_slb(
        &self,
        region_id: &str,
        load_balancer_id: &str,
        listener_port: u16,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, AliyunDeployError> {
        let cert_name = format!(
            "frpcert-{}",
            Utc::now().format("%Y%m%d%H%M%S")
        );
        let uploaded = self
            .call(
                &self.slb_endpoint,
                SLB_VERSION,
                "UploadServerCertificate",
                vec![
                    ("RegionId".into(), region_id.to_string()),
                    ("ServerCertificateName".into(), cert_name),
                    ("ServerCertificate".into(), cert_pem.to_string()),
                    ("PrivateKey".into(), key_pem.to_string()),
                ],
            )
            .await?;
        let cert_id = uploaded
            .get("ServerCertificateId")
            .and_then(Value::as_str)
            .ok_or_else(|| AliyunDeployError::Invalid("UploadServerCertificate 响应缺少 ServerCertificateId".into()))?
            .to_string();
        self.call(
            &self.slb_endpoint,
            SLB_VERSION,
            "SetListenerAttribute",
            vec![
                ("RegionId".into(), region_id.to_string()),
                ("LoadBalancerId".into(), load_balancer_id.to_string()),
                ("ListenerPort".into(), listener_port.to_string()),
                ("ServerCertificateId".into(), cert_id.clone()),
            ],
        )
        .await?;
        Ok(format!("SLB 监听证书已更新（{cert_id}）"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_secrets() {
        let deployer = AliyunDeployer::new("LTAI-secret-id", "super-secret").unwrap();
        let rendered = format!("{deployer:?}");
        assert!(!rendered.contains("secret-id"));
        assert!(!rendered.contains("super-secret"));
    }

    #[test]
    fn parses_api_error() {
        let err = parse_error(
            400,
            r#"{"RequestId":"req-1","Code":"InvalidDomainName.NoExist","Message":"域名不存在"}"#,
        );
        match err {
            AliyunDeployError::Api {
                code,
                message,
                request_id,
            } => {
                assert_eq!(code, "InvalidDomainName.NoExist");
                assert_eq!(message, "域名不存在");
                assert_eq!(request_id.as_deref(), Some("req-1"));
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(
            parse_error(502, "<html>bad gateway</html>"),
            AliyunDeployError::Api { .. }
        ));
    }
}

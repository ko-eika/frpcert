//! 腾讯云证书部署客户端：CDN（`UpdateCertificate`）与 CLB（上传证书 + 修改监听器）。
//!
//! 鉴权走腾讯云 API v3（[`crate::tencent::TencentClient`]）；密钥只从环境变量读取。

use chrono::Utc;
use serde_json::{Value, json};

use crate::tencent::{TencentClient, TencentError};

const CDN_ENDPOINT: &str = "https://cdn.tencentcloudapi.com";
const CLB_ENDPOINT: &str = "https://clb.tencentcloudapi.com";
const CDN_SERVICE: &str = "cdn";
const CLB_SERVICE: &str = "clb";
const CDN_VERSION: &str = "2018-06-06";
const CLB_VERSION: &str = "2018-03-17";

pub type TencentDeployError = TencentError;

#[derive(Clone)]
pub struct TencentDeployer {
    secret_id: String,
    secret_key: String,
    cdn_endpoint: String,
    clb_endpoint: String,
}

impl std::fmt::Debug for TencentDeployer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TencentDeployer")
            .field("secret_id", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .field("cdn_endpoint", &self.cdn_endpoint)
            .field("clb_endpoint", &self.clb_endpoint)
            .finish()
    }
}

impl TencentDeployer {
    pub fn new(
        secret_id: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, TencentDeployError> {
        let secret_id = secret_id.into().trim().to_string();
        let secret_key = secret_key.into().trim().to_string();
        if secret_id.is_empty() || secret_key.is_empty() {
            return Err(TencentDeployError::Invalid(
                "腾讯云 SecretId / SecretKey 不能为空".into(),
            ));
        }
        // 提前校验默认端点初始化可用（不在构造时发请求）
        TencentClient::new(
            &secret_id,
            &secret_key,
            CDN_SERVICE,
            CDN_VERSION,
            CDN_ENDPOINT,
        )?;
        Ok(Self {
            secret_id,
            secret_key,
            cdn_endpoint: CDN_ENDPOINT.to_string(),
            clb_endpoint: CLB_ENDPOINT.to_string(),
        })
    }

    /// 指向自定义端点（测试用本地 mock）。
    pub fn with_endpoints(mut self, cdn: impl Into<String>, clb: impl Into<String>) -> Self {
        self.cdn_endpoint = cdn.into();
        self.clb_endpoint = clb.into();
        self
    }

    fn cdn_client(&self) -> Result<TencentClient, TencentDeployError> {
        TencentClient::new(
            &self.secret_id,
            &self.secret_key,
            CDN_SERVICE,
            CDN_VERSION,
            &self.cdn_endpoint,
        )
    }

    fn clb_client(&self, region: &str) -> Result<TencentClient, TencentDeployError> {
        Ok(TencentClient::new(
            &self.secret_id,
            &self.secret_key,
            CLB_SERVICE,
            CLB_VERSION,
            &self.clb_endpoint,
        )?
        .with_region(region))
    }

    /// 更新腾讯云 CDN 加速域名证书（`UpdateCertificate`）。
    pub async fn deploy_cdn(
        &self,
        cdn_domain: &str,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, TencentDeployError> {
        let client = self.cdn_client()?;
        client
            .call(
                "UpdateCertificate",
                &json!({
                    "Domain": cdn_domain,
                    "Certificate": cert_pem,
                    "PrivateKey": key_pem,
                }),
            )
            .await?;
        Ok(format!("CDN 证书已更新（{cdn_domain}）"))
    }

    /// 上传证书到腾讯云 CLB 并绑定到指定监听器。
    pub async fn deploy_clb(
        &self,
        region: &str,
        load_balancer_id: &str,
        listener_id: &str,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, TencentDeployError> {
        let client = self.clb_client(region)?;
        let uploaded = client
            .call(
                "UploadCertificate",
                &json!({
                    "CertificateContent": cert_pem,
                    "CertificatePrivateKey": key_pem,
                    "CertificateName": format!("frpcert-{}", Utc::now().timestamp()),
                    "CertificateType": "SVR",
                }),
            )
            .await?;
        let cert_id = uploaded
            .get("CertificateId")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                TencentDeployError::Invalid("UploadCertificate 响应缺少 CertificateId".into())
            })?
            .to_string();
        client
            .call(
                "ModifyListener",
                &json!({
                    "LoadBalancerId": load_balancer_id,
                    "ListenerId": listener_id,
                    "Certificate": {
                        "SSLMode": "UNIDIRECTIONAL",
                        "CertId": cert_id,
                    },
                }),
            )
            .await?;
        Ok(format!("CLB 监听证书已更新（{cert_id}）"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_prints_secrets() {
        let deployer = TencentDeployer::new("AKID-secret-id", "super-secret-key").unwrap();
        let rendered = format!("{deployer:?}");
        assert!(!rendered.contains("secret-id"));
        assert!(!rendered.contains("super-secret-key"));
    }

    #[test]
    fn rejects_empty_credentials() {
        assert!(TencentDeployer::new("", "secret").is_err());
        assert!(TencentDeployer::new("id", "  ").is_err());
    }
}

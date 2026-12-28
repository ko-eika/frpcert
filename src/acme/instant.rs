//! [`CertProvider`] 的 instant-acme 实现：Let's Encrypt + DNS-01（阿里云云解析）。
//!
//! 流程：加载/创建 ACME 账户 → 下单 → 逐个授权写 TXT 并等传播 → 提交挑战 →
//! 等订单就绪 → 用自生成的 ECDSA P-256 密钥和 CSR 定稿 → 下载证书链 → 原子落盘。
//! TXT 记录无论成功失败都会被清理。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt,
    NewAccount, NewOrder, Order, OrderStatus, RetryPolicy,
};
use rcgen::{CertificateParams, DistinguishedName, KeyPair, PKCS_ECDSA_P256_SHA256};
use tracing::{info, warn};

use super::certfile;
use super::dns01;
use super::{
    CertError, CertProvider, DnsChallenge, DnsProviderKind, IssueRequest, IssuedCert,
    PresentedRecord, normalize_names,
};

/// 订单就绪前的轮询上限（ACME 校验通常几秒到一分钟）。
const READY_TIMEOUT: Duration = Duration::from_secs(300);
/// 定稿后取证书的轮询上限。
const CERTIFICATE_TIMEOUT: Duration = Duration::from_secs(180);
const POLL_INITIAL_DELAY: Duration = Duration::from_secs(2);
const PROPAGATION_INTERVAL: Duration = Duration::from_secs(5);

pub struct InstantAcmeProvider {
    /// 已配置凭证的 DNS 解析服务商（阿里云 / 腾讯云 DNSPod，可同时存在）。
    providers: HashMap<DnsProviderKind, Arc<dyn DnsChallenge>>,
    account_dir: PathBuf,
    /// 确认 TXT 可见后再等一小会儿，降低 ACME 多视角校验踩到旧缓存的概率。
    settle_delay: Duration,
}

impl InstantAcmeProvider {
    /// `account_dir` 存放 ACME 账户密钥（staging 与生产各一份），应位于 `/data/acme`。
    pub fn new(
        providers: HashMap<DnsProviderKind, Arc<dyn DnsChallenge>>,
        account_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            providers,
            account_dir: account_dir.into(),
            settle_delay: Duration::from_secs(5),
        }
    }

    pub fn with_settle_delay(mut self, delay: Duration) -> Self {
        self.settle_delay = delay;
        self
    }

    /// 某个 DNS 服务商是否已配置凭证。
    pub fn has_provider(&self, kind: DnsProviderKind) -> bool {
        self.providers.contains_key(&kind)
    }

    async fn account(&self, staging: bool, email: Option<&str>) -> Result<Account, CertError> {
        let path = self.account_dir.join(if staging {
            "account-staging.json"
        } else {
            "account-prod.json"
        });
        if let Some(bytes) = read_optional(&path).await? {
            let credentials: AccountCredentials =
                serde_json::from_slice(&bytes).map_err(|err| {
                    CertError::Other(format!("ACME 账户文件 {} 无法解析：{err}", path.display()))
                })?;
            info!(path = %path.display(), "复用已有 ACME 账户");
            return Ok(Account::builder()?.from_credentials(credentials).await?);
        }

        let contact: Vec<String> = email
            .map(|mail| format!("mailto:{mail}"))
            .into_iter()
            .collect();
        let contact: Vec<&str> = contact.iter().map(String::as_str).collect();
        let (account, credentials) = Account::builder()?
            .create(
                &NewAccount {
                    contact: &contact,
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                directory_url(staging).to_string(),
                None,
            )
            .await?;
        let json = serde_json::to_vec_pretty(&credentials)
            .map_err(|err| CertError::Other(format!("序列化 ACME 账户失败：{err}")))?;
        certfile::write_private_file(&path, &json)?;
        info!(path = %path.display(), staging, "已创建 ACME 账户");
        Ok(account)
    }

    async fn wait_propagation(
        &self,
        record: &PresentedRecord,
        timeout: Duration,
    ) -> Result<(), CertError> {
        let authoritative = dns01::authoritative_nameservers(&record.zone).await;
        let (groups, require_all) = if authoritative.is_empty() {
            warn!(zone = %record.zone, "拿不到权威 NS，改用公共 DNS 确认传播");
            let groups = dns01::PUBLIC_RESOLVERS
                .iter()
                .map(|ip| dns01::NameServerGroup::single(*ip))
                .collect();
            (groups, false)
        } else {
            (authoritative, true)
        };
        dns01::wait_for_txt(
            &record.fqdn,
            &record.value,
            &groups,
            require_all,
            timeout,
            PROPAGATION_INTERVAL,
        )
        .await
        .map_err(|err| CertError::PropagationTimeout(format!("{}：{err}", record.fqdn)))?;
        tokio::time::sleep(self.settle_delay).await;
        Ok(())
    }

    /// 完成全部授权并取回证书链；写入的 TXT 记录追加到 `presented`，由调用方负责清理。
    async fn run_order(
        &self,
        dns: &Arc<dyn DnsChallenge>,
        order: &mut Order,
        csr_der: &[u8],
        presented: &mut Vec<PresentedRecord>,
        propagation_timeout: Duration,
    ) -> Result<String, CertError> {
        {
            let mut authorizations = order.authorizations();
            while let Some(result) = authorizations.next().await {
                let mut authorization = result?;
                match authorization.status {
                    AuthorizationStatus::Pending => {}
                    AuthorizationStatus::Valid => {
                        info!(identifier = %authorization.identifier(), "授权仍然有效，跳过挑战");
                        continue;
                    }
                    other => {
                        return Err(CertError::Other(format!("授权状态异常：{other:?}")));
                    }
                }
                let mut challenge = authorization
                    .challenge(ChallengeType::Dns01)
                    .ok_or_else(|| CertError::Other("ACME 服务器没有提供 dns-01 挑战".into()))?;
                let identifier = challenge.identifier().to_string();
                let value = challenge.key_authorization().dns_value();

                let record = dns.present(&identifier, &value).await?;
                presented.push(record);
                let record = presented.last().expect("刚刚 push 的记录");
                self.wait_propagation(record, propagation_timeout).await?;
                challenge.set_ready().await?;
                info!(%identifier, "已提交 dns-01 挑战");
            }
        }

        let status = order.poll_ready(&retry_policy(READY_TIMEOUT)).await?;
        if status != OrderStatus::Ready {
            return Err(CertError::Other(format!(
                "订单未就绪（{status:?}）：{}",
                describe_failures(order).await
            )));
        }
        order.finalize_csr(csr_der).await?;
        Ok(order
            .poll_certificate(&retry_policy(CERTIFICATE_TIMEOUT))
            .await?)
    }
}

#[async_trait]
impl CertProvider for InstantAcmeProvider {
    async fn issue(&self, req: &IssueRequest) -> Result<IssuedCert, CertError> {
        let names = normalize_names(&req.domain, &req.extra_domains)?;
        info!(
            domain = %req.domain,
            staging = req.staging,
            names = %names.join(","),
            "开始签发证书"
        );

        let dns = self
            .providers
            .get(&req.dns_provider)
            .cloned()
            .ok_or_else(|| {
                CertError::DnsUnavailable(format!(
                    "未配置{}的 API 凭证（{}）",
                    req.dns_provider.label(),
                    match req.dns_provider {
                        DnsProviderKind::Aliyun => "阿里云 AccessKey ID / Secret",
                        DnsProviderKind::Tencent => "腾讯云 SecretId / SecretKey",
                    }
                ))
            })?;
        let account = self.account(req.staging, req.email.as_deref()).await?;
        let identifiers: Vec<Identifier> = names.iter().cloned().map(Identifier::Dns).collect();
        let mut order = account.new_order(&NewOrder::new(&identifiers)).await?;
        let (key_pem, csr_der) = make_csr(&names)?;

        let mut presented: Vec<PresentedRecord> = Vec::new();
        let result = self
            .run_order(
                &dns,
                &mut order,
                &csr_der,
                &mut presented,
                req.propagation_timeout,
            )
            .await;
        for record in &presented {
            if let Err(err) = dns.cleanup(record).await {
                warn!(
                    fqdn = %record.fqdn,
                    record_id = %record.record_id,
                    provider = req.dns_provider.as_str(),
                    error = %err,
                    "清理 DNS-01 记录失败，请到 DNS 服务商控制台手动删除"
                );
            }
        }
        let chain_pem = result?;

        let files = certfile::write_cert_files(&req.out_dir, &chain_pem, &key_pem)?;
        let meta = certfile::parse_leaf_cert(&chain_pem)?;
        info!(
            domain = %req.domain,
            not_after = %meta.not_after,
            issuer = %meta.issuer,
            "证书签发成功"
        );
        Ok(IssuedCert {
            not_before: meta.not_before,
            not_after: meta.not_after,
            issuer: meta.issuer,
            serial: meta.serial,
            sans: meta.sans,
            fullchain: files.fullchain,
            privkey: files.privkey,
            cert: files.cert,
            chain: files.chain,
        })
    }
}

fn directory_url(staging: bool) -> &'static str {
    if staging {
        LetsEncrypt::Staging.url()
    } else {
        LetsEncrypt::Production.url()
    }
}

fn retry_policy(timeout: Duration) -> RetryPolicy {
    RetryPolicy::default()
        .initial_delay(POLL_INITIAL_DELAY)
        .timeout(timeout)
}

/// 生成 ECDSA P-256 私钥和覆盖全部 SAN 的 CSR（DER）。
fn make_csr(names: &[String]) -> Result<(String, Vec<u8>), CertError> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|err| CertError::Crypto(err.to_string()))?;
    let mut params =
        CertificateParams::new(names.to_vec()).map_err(|err| CertError::Crypto(err.to_string()))?;
    params.distinguished_name = DistinguishedName::new();
    let csr = params
        .serialize_request(&key)
        .map_err(|err| CertError::Crypto(err.to_string()))?;
    Ok((key.serialize_pem(), csr.der().as_ref().to_vec()))
}

/// 订单失败时收集各授权里挑战的错误详情，方便定位是哪个域名没过。
async fn describe_failures(order: &mut Order) -> String {
    let mut messages = Vec::new();
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        if authorization.refresh().await.is_err() {
            continue;
        }
        let identifier = authorization.identifier().to_string();
        for challenge in &authorization.challenges {
            if let Some(problem) = &challenge.error {
                messages.push(format!("{identifier}: {problem}"));
            }
        }
    }
    messages.join("；")
}

async fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, CertError> {
    match tokio::fs::read(path).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(CertError::Io(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_url_picks_staging_or_production() {
        assert_eq!(
            directory_url(true),
            "https://acme-staging-v02.api.letsencrypt.org/directory"
        );
        assert_eq!(
            directory_url(false),
            "https://acme-v02.api.letsencrypt.org/directory"
        );
    }

    #[test]
    fn make_csr_covers_all_names_with_pkcs8_key() {
        let names = vec!["app.example.com".to_string(), "*.example.com".to_string()];
        let (key_pem, csr_der) = make_csr(&names).unwrap();
        assert!(key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert!(!csr_der.is_empty());
        // 同一个密钥每次生成的 CSR 不同（rcgen 会带随机属性），这里只验证可重复生成。
        let (key_pem2, _) = make_csr(&names).unwrap();
        assert_ne!(key_pem, key_pem2);
    }

    // 注：rcgen 的 CertificateParams::new 不校验域名合法性（"not a domain" 也能生成 CSR），
    // 入口处由 normalize_names 把关，issue() 总是先规范化再调用 make_csr。
}

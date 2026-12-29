//! 证书部署 / 同步目标：证书签发、续签或上传成功后自动同步到云平台服务。
//!
//! 支持的目标类型：
//! - `aliyun_cdn`：阿里云 CDN 加速域名证书（`SetCdnDomainSSLCertificate`）
//! - `aliyun_slb`：阿里云 SLB HTTPS 监听证书（`UploadServerCertificate` + `SetListenerAttribute`）
//! - `tencent_cdn`：腾讯云 CDN 加速域名证书（`UpdateCertificate`）
//! - `tencent_clb`：腾讯云 CLB 监听器证书（`UploadCertificate` + `ModifyListener`）
//!
//! 每个域名可配置多个同步目标；同步结果写回 `deploy_targets.last_status/last_error/last_sync_at`
//! 并记录事件日志。任何错误消息都不包含证书私钥内容或云 API 密钥。

pub mod aliyun;
pub mod tencent;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, SqlitePool};
use tracing::{info, warn};

use crate::config::Config;
use crate::db;
use crate::domains;
use crate::settings::CloudCredentials;

pub const KIND_ALIYUN_CDN: &str = "aliyun_cdn";
pub const KIND_ALIYUN_SLB: &str = "aliyun_slb";
pub const KIND_TENCENT_CDN: &str = "tencent_cdn";
pub const KIND_TENCENT_CLB: &str = "tencent_clb";

pub const ALL_KINDS: &[&str] = &[
    KIND_ALIYUN_CDN,
    KIND_ALIYUN_SLB,
    KIND_TENCENT_CDN,
    KIND_TENCENT_CLB,
];

pub const STATUS_PENDING: &str = "pending";
pub const STATUS_OK: &str = "ok";
pub const STATUS_ERROR: &str = "error";

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        KIND_ALIYUN_CDN => "阿里云 CDN",
        KIND_ALIYUN_SLB => "阿里云 SLB",
        KIND_TENCENT_CDN => "腾讯云 CDN",
        KIND_TENCENT_CLB => "腾讯云 CLB",
        _ => "未知平台",
    }
}

/// 事件日志英文文案用的平台名。
pub fn kind_label_en(kind: &str) -> &'static str {
    match kind {
        KIND_ALIYUN_CDN => "Alibaba Cloud CDN",
        KIND_ALIYUN_SLB => "Alibaba Cloud SLB",
        KIND_TENCENT_CDN => "Tencent Cloud CDN",
        KIND_TENCENT_CLB => "Tencent Cloud CLB",
        _ => "Unknown platform",
    }
}

pub fn normalize_kind(raw: &str) -> Result<&'static str, String> {
    let value = raw.trim().to_ascii_lowercase();
    match value.as_str() {
        "aliyun_cdn" | "ali_cdn" => Ok(KIND_ALIYUN_CDN),
        "aliyun_slb" | "ali_slb" | "aliyun_alb" => Ok(KIND_ALIYUN_SLB),
        "tencent_cdn" | "tx_cdn" => Ok(KIND_TENCENT_CDN),
        "tencent_clb" | "tx_clb" => Ok(KIND_TENCENT_CLB),
        _ => Err(format!(
            "不支持的同步目标类型「{raw}」，可选：aliyun_cdn、aliyun_slb、tencent_cdn、tencent_clb"
        )),
    }
}

/// `aliyun_cdn` / `tencent_cdn` 的配置：加速域名。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CdnTargetConfig {
    /// CDN 控制台里配置的加速域名（如 `static.example.com`）。
    pub domain: String,
}

/// `aliyun_slb` 的配置：地域 + 负载均衡实例 + HTTPS 监听端口。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AliyunSlbTargetConfig {
    pub region_id: String,
    pub load_balancer_id: String,
    pub listener_port: u16,
}

/// `tencent_clb` 的配置：地域 + 负载均衡实例 + 监听器 ID。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TencentClbTargetConfig {
    pub region: String,
    pub load_balancer_id: String,
    pub listener_id: String,
}

/// 校验后的同步目标输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTarget {
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub config: Value,
}

fn valid_region(raw: &str) -> bool {
    let value = raw.trim();
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_cloud_id(raw: &str) -> bool {
    let value = raw.trim();
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// 校验并规范化同步目标的类型、名称与配置。
pub fn validate_target(
    kind_raw: &str,
    name_raw: &str,
    enabled: bool,
    config: &Value,
) -> Result<ValidatedTarget, String> {
    let kind = normalize_kind(kind_raw)?.to_string();
    let name = name_raw.trim().to_string();
    if name.chars().count() > 64 {
        return Err("目标名称不能超过 64 个字符".into());
    }
    if name.chars().any(|ch| ch.is_control()) {
        return Err("目标名称包含非法字符".into());
    }
    let config = match kind.as_str() {
        KIND_ALIYUN_CDN | KIND_TENCENT_CDN => {
            let parsed: CdnTargetConfig = serde_json::from_value(config.clone())
                .map_err(|err| format!("CDN 目标配置不合法：{err}"))?;
            let domain = crate::acme::normalize_domain(&parsed.domain, false)
                .map_err(|err| format!("CDN 加速域名不合法：{err}"))?;
            serde_json::to_value(CdnTargetConfig { domain }).map_err(|err| err.to_string())?
        }
        KIND_ALIYUN_SLB => {
            let mut parsed: AliyunSlbTargetConfig = serde_json::from_value(config.clone())
                .map_err(|err| format!("阿里云 SLB 目标配置不合法：{err}"))?;
            parsed.region_id = parsed.region_id.trim().to_string();
            parsed.load_balancer_id = parsed.load_balancer_id.trim().to_string();
            if !valid_region(&parsed.region_id) {
                return Err(format!("地域不合法：{}", parsed.region_id));
            }
            if !valid_cloud_id(&parsed.load_balancer_id) {
                return Err(format!("负载均衡 ID 不合法：{}", parsed.load_balancer_id));
            }
            if parsed.listener_port == 0 {
                return Err("HTTPS 监听端口应在 1..=65535".into());
            }
            serde_json::to_value(parsed).map_err(|err| err.to_string())?
        }
        KIND_TENCENT_CLB => {
            let mut parsed: TencentClbTargetConfig = serde_json::from_value(config.clone())
                .map_err(|err| format!("腾讯云 CLB 目标配置不合法：{err}"))?;
            parsed.region = parsed.region.trim().to_string();
            parsed.load_balancer_id = parsed.load_balancer_id.trim().to_string();
            parsed.listener_id = parsed.listener_id.trim().to_string();
            if !valid_region(&parsed.region) {
                return Err(format!("地域不合法：{}", parsed.region));
            }
            if !valid_cloud_id(&parsed.load_balancer_id) {
                return Err(format!("负载均衡 ID 不合法：{}", parsed.load_balancer_id));
            }
            if !valid_cloud_id(&parsed.listener_id) {
                return Err(format!("监听器 ID 不合法：{}", parsed.listener_id));
            }
            serde_json::to_value(parsed).map_err(|err| err.to_string())?
        }
        other => return Err(format!("不支持的同步目标类型：{other}")),
    };
    Ok(ValidatedTarget {
        kind,
        name,
        enabled,
        config,
    })
}

/// 目标的简短摘要，用于界面与事件日志。
pub fn config_summary(kind: &str, config: &Value) -> String {
    match kind {
        KIND_ALIYUN_CDN | KIND_TENCENT_CDN => config
            .get("domain")
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_string(),
        KIND_ALIYUN_SLB => format!(
            "{} / {} :{}",
            config
                .get("region_id")
                .and_then(Value::as_str)
                .unwrap_or("-"),
            config
                .get("load_balancer_id")
                .and_then(Value::as_str)
                .unwrap_or("-"),
            config
                .get("listener_port")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        ),
        KIND_TENCENT_CLB => format!(
            "{} / {} / {}",
            config.get("region").and_then(Value::as_str).unwrap_or("-"),
            config
                .get("load_balancer_id")
                .and_then(Value::as_str)
                .unwrap_or("-"),
            config
                .get("listener_id")
                .and_then(Value::as_str)
                .unwrap_or("-")
        ),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct DeployTargetRow {
    pub id: i64,
    pub domain_id: i64,
    pub kind: String,
    pub name: String,
    pub enabled: i64,
    pub config: String,
    pub last_status: String,
    pub last_error: Option<String>,
    pub last_sync_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeployTargetView {
    pub id: i64,
    pub domain_id: i64,
    pub kind: String,
    pub kind_label: String,
    pub name: String,
    pub enabled: bool,
    pub config: Value,
    pub summary: String,
    pub last_status: String,
    pub last_error: Option<String>,
    pub last_sync_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl DeployTargetRow {
    pub fn view(&self) -> DeployTargetView {
        let config: Value = serde_json::from_str(&self.config).unwrap_or(Value::Null);
        DeployTargetView {
            id: self.id,
            domain_id: self.domain_id,
            kind: self.kind.clone(),
            kind_label: kind_label(&self.kind).to_string(),
            name: self.name.clone(),
            enabled: self.enabled != 0,
            summary: config_summary(&self.kind, &config),
            config,
            last_status: self.last_status.clone(),
            last_error: self.last_error.clone(),
            last_sync_at: self.last_sync_at.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

pub async fn list_for_domain(
    db: &SqlitePool,
    domain_id: i64,
) -> Result<Vec<DeployTargetRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, domain_id, kind, name, enabled, config, last_status, last_error, \
         last_sync_at, created_at, updated_at \
         FROM deploy_targets WHERE domain_id = ? ORDER BY id ASC",
    )
    .bind(domain_id)
    .fetch_all(db)
    .await
}

pub async fn get(
    db: &SqlitePool,
    domain_id: i64,
    target_id: i64,
) -> Result<Option<DeployTargetRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, domain_id, kind, name, enabled, config, last_status, last_error, \
         last_sync_at, created_at, updated_at \
         FROM deploy_targets WHERE domain_id = ? AND id = ?",
    )
    .bind(domain_id)
    .bind(target_id)
    .fetch_optional(db)
    .await
}

pub async fn insert(
    db: &SqlitePool,
    domain_id: i64,
    input: &ValidatedTarget,
) -> Result<DeployTargetRow, sqlx::Error> {
    let now = db::now_iso();
    let result = sqlx::query(
        "INSERT INTO deploy_targets (domain_id, kind, name, enabled, config, last_status, \
         last_error, last_sync_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, 'pending', NULL, NULL, ?, ?)",
    )
    .bind(domain_id)
    .bind(&input.kind)
    .bind(&input.name)
    .bind(i64::from(input.enabled))
    .bind(input.config.to_string())
    .bind(&now)
    .bind(&now)
    .execute(db)
    .await?;
    get(db, domain_id, result.last_insert_rowid())
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

pub async fn update(
    db: &SqlitePool,
    domain_id: i64,
    target_id: i64,
    input: &ValidatedTarget,
) -> Result<Option<DeployTargetRow>, sqlx::Error> {
    let now = db::now_iso();
    sqlx::query(
        "UPDATE deploy_targets SET kind = ?, name = ?, enabled = ?, config = ?, \
         last_status = 'pending', last_error = NULL, last_sync_at = NULL, updated_at = ? \
         WHERE domain_id = ? AND id = ?",
    )
    .bind(&input.kind)
    .bind(&input.name)
    .bind(i64::from(input.enabled))
    .bind(input.config.to_string())
    .bind(&now)
    .bind(domain_id)
    .bind(target_id)
    .execute(db)
    .await?;
    get(db, domain_id, target_id).await
}

pub async fn delete(db: &SqlitePool, domain_id: i64, target_id: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM deploy_targets WHERE domain_id = ? AND id = ?")
        .bind(domain_id)
        .bind(target_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn record_result(
    db: &SqlitePool,
    target_id: i64,
    status: &str,
    error: Option<&str>,
    synced_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE deploy_targets SET last_status = ?, last_error = ?, last_sync_at = ?, \
         updated_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(error)
    .bind(synced_at)
    .bind(synced_at)
    .bind(target_id)
    .execute(db)
    .await?;
    Ok(())
}

/// 单次同步的返回结果（接口手动同步时返回给前端）。
#[derive(Debug, Clone, Serialize)]
pub struct TargetSyncResult {
    pub target_id: i64,
    pub kind: String,
    pub kind_label: String,
    pub name: String,
    pub ok: bool,
    pub message: String,
}

/// 云平台证书部署执行器（默认按目标类型调用阿里云 / 腾讯云 API；测试可注入 Mock）。
#[async_trait]
pub trait CloudDeployer: Send + Sync {
    /// 把证书同步到指定目标；成功返回不含敏感信息的说明，失败返回可直接展示的错误。
    async fn deploy(
        &self,
        kind: &str,
        config: &Value,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, String>;
}

/// 默认部署器：按系统设置里的凭证构造阿里云 / 腾讯云客户端。
pub struct DefaultCloudDeployer {
    creds: CloudCredentials,
}

impl DefaultCloudDeployer {
    pub fn new(creds: CloudCredentials) -> Self {
        Self { creds }
    }

    fn missing_aliyun() -> String {
        "未配置阿里云 API 凭证（可在「系统设置 → 云平台 API 凭证」填写阿里云 AccessKey ID / Secret）".into()
    }

    fn missing_tencent() -> String {
        "未配置腾讯云 API 凭证（可在「系统设置 → 云平台 API 凭证」填写腾讯云 SecretId / SecretKey）"
            .into()
    }
}

#[async_trait]
impl CloudDeployer for DefaultCloudDeployer {
    async fn deploy(
        &self,
        kind: &str,
        config: &Value,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, String> {
        match kind {
            KIND_ALIYUN_CDN | KIND_ALIYUN_SLB => {
                let (key, secret) = self
                    .creds
                    .aliyun
                    .as_ref()
                    .ok_or_else(Self::missing_aliyun)?;
                let deployer = aliyun::AliyunDeployer::new(key.clone(), secret.clone())
                    .map_err(|err| err.to_string())?;
                if kind == KIND_ALIYUN_CDN {
                    let cfg: CdnTargetConfig = serde_json::from_value(config.clone())
                        .map_err(|err| format!("CDN 目标配置不合法：{err}"))?;
                    deployer
                        .deploy_cdn(&cfg.domain, cert_pem, key_pem)
                        .await
                        .map_err(|err| err.to_string())
                } else {
                    let cfg: AliyunSlbTargetConfig = serde_json::from_value(config.clone())
                        .map_err(|err| format!("SLB 目标配置不合法：{err}"))?;
                    deployer
                        .deploy_slb(
                            &cfg.region_id,
                            &cfg.load_balancer_id,
                            cfg.listener_port,
                            cert_pem,
                            key_pem,
                        )
                        .await
                        .map_err(|err| err.to_string())
                }
            }
            KIND_TENCENT_CDN | KIND_TENCENT_CLB => {
                let (id, secret) = self
                    .creds
                    .tencent
                    .as_ref()
                    .ok_or_else(Self::missing_tencent)?;
                let deployer = tencent::TencentDeployer::new(id.clone(), secret.clone())
                    .map_err(|err| err.to_string())?;
                if kind == KIND_TENCENT_CDN {
                    let cfg: CdnTargetConfig = serde_json::from_value(config.clone())
                        .map_err(|err| format!("CDN 目标配置不合法：{err}"))?;
                    deployer
                        .deploy_cdn(&cfg.domain, cert_pem, key_pem)
                        .await
                        .map_err(|err| err.to_string())
                } else {
                    let cfg: TencentClbTargetConfig = serde_json::from_value(config.clone())
                        .map_err(|err| format!("CLB 目标配置不合法：{err}"))?;
                    deployer
                        .deploy_clb(
                            &cfg.region,
                            &cfg.load_balancer_id,
                            &cfg.listener_id,
                            cert_pem,
                            key_pem,
                        )
                        .await
                        .map_err(|err| err.to_string())
                }
            }
            other => Err(format!("不支持的同步目标类型：{other}")),
        }
    }
}

/// 证书同步管理器：管理同步目标的部署执行与结果记录。
/// 凭证保存后可通过 [`set_credentials`](Self::set_credentials) 热更新（注入的测试部署器保持不变）。
#[derive(Clone)]
pub struct DeployManager {
    db: SqlitePool,
    config: Arc<Config>,
    deployer: Arc<RwLock<Arc<dyn CloudDeployer>>>,
    custom_deployer: bool,
}

impl DeployManager {
    pub fn new(db: SqlitePool, config: Arc<Config>) -> Self {
        let deployer: Arc<dyn CloudDeployer> =
            Arc::new(DefaultCloudDeployer::new(CloudCredentials::default()));
        Self {
            db,
            config,
            deployer: Arc::new(RwLock::new(deployer)),
            custom_deployer: false,
        }
    }

    pub fn with_deployer(
        db: SqlitePool,
        config: Arc<Config>,
        deployer: Arc<dyn CloudDeployer>,
    ) -> Self {
        Self {
            db,
            config,
            deployer: Arc::new(RwLock::new(deployer)),
            custom_deployer: true,
        }
    }

    /// 凭证变更后刷新默认部署器（保存设置后立即生效，无需重启）。
    pub fn set_credentials(&self, creds: &CloudCredentials) {
        if self.custom_deployer {
            return;
        }
        let deployer: Arc<dyn CloudDeployer> = Arc::new(DefaultCloudDeployer::new(creds.clone()));
        *self.deployer.write().expect("部署器锁未被污染") = deployer;
    }

    fn deployer(&self) -> Arc<dyn CloudDeployer> {
        self.deployer.read().expect("部署器锁未被污染").clone()
    }

    pub fn db(&self) -> &SqlitePool {
        &self.db
    }

    /// 同步该域名下所有启用的同步目标；结果写库并记事件。没有目标时返回空列表。
    pub async fn sync_domain(&self, domain_id: i64) -> Vec<TargetSyncResult> {
        let domain = match domains::get(&self.db, domain_id).await {
            Ok(Some(row)) => row,
            Ok(None) => return Vec::new(),
            Err(err) => {
                warn!(%err, domain_id, "读取域名失败，跳过证书同步");
                return Vec::new();
            }
        };
        let targets = match list_for_domain(&self.db, domain_id).await {
            Ok(rows) => rows,
            Err(err) => {
                warn!(%err, domain_id, "读取证书同步目标失败");
                return Vec::new();
            }
        };
        let targets: Vec<DeployTargetRow> =
            targets.into_iter().filter(|t| t.enabled != 0).collect();
        if targets.is_empty() {
            return Vec::new();
        }
        let cert_dir: PathBuf = domains::cert_dir(&self.config.data_dir, &domain.domain);
        let cert_pem = tokio::fs::read_to_string(cert_dir.join("fullchain.pem")).await;
        let key_pem = tokio::fs::read_to_string(cert_dir.join("privkey.pem")).await;
        let (cert_pem, key_pem) = match (cert_pem, key_pem) {
            (Ok(cert), Ok(key)) => (cert, key),
            _ => {
                let message = "证书文件不存在（fullchain.pem / privkey.pem），无法同步";
                let mut results = Vec::new();
                for target in &targets {
                    let _ = record_result(
                        &self.db,
                        target.id,
                        STATUS_ERROR,
                        Some(message),
                        &db::now_iso(),
                    )
                    .await;
                    self.log_target(&domain.domain, target, Err(message.to_string()))
                        .await;
                    results.push(TargetSyncResult {
                        target_id: target.id,
                        kind: target.kind.clone(),
                        kind_label: kind_label(&target.kind).to_string(),
                        name: target.name.clone(),
                        ok: false,
                        message: message.to_string(),
                    });
                }
                return results;
            }
        };

        let deployer = self.deployer();
        let mut results = Vec::with_capacity(targets.len());
        for target in &targets {
            let config: Value = serde_json::from_str(&target.config).unwrap_or(Value::Null);
            let outcome = deployer
                .deploy(&target.kind, &config, &cert_pem, &key_pem)
                .await;
            let now = db::now_iso();
            let (ok, message) = match outcome {
                Ok(detail) => {
                    if let Err(err) =
                        record_result(&self.db, target.id, STATUS_OK, None, &now).await
                    {
                        warn!(%err, target_id = target.id, "写入证书同步结果失败");
                    }
                    (true, detail)
                }
                Err(err) => {
                    if let Err(db_err) =
                        record_result(&self.db, target.id, STATUS_ERROR, Some(&err), &now).await
                    {
                        warn!(%db_err, target_id = target.id, "写入证书同步结果失败");
                    }
                    (false, err)
                }
            };
            self.log_target(
                &domain.domain,
                target,
                if ok {
                    Ok(message.as_str())
                } else {
                    Err(message.clone())
                },
            )
            .await;
            results.push(TargetSyncResult {
                target_id: target.id,
                kind: target.kind.clone(),
                kind_label: kind_label(&target.kind).to_string(),
                name: target.name.clone(),
                ok,
                message,
            });
        }
        results
    }

    /// 后台同步（证书签发 / 上传 / 目标变更后调用，不阻塞请求）。
    pub fn spawn_sync_domain(&self, domain_id: i64) {
        let this = self.clone();
        tokio::spawn(async move {
            let results = this.sync_domain(domain_id).await;
            if !results.is_empty() {
                info!(
                    domain_id,
                    ok = results.iter().filter(|r| r.ok).count(),
                    failed = results.iter().filter(|r| !r.ok).count(),
                    "证书同步完成"
                );
            }
        });
    }

    async fn log_target(
        &self,
        domain: &str,
        target: &DeployTargetRow,
        outcome: Result<&str, String>,
    ) {
        let config: Value = serde_json::from_str(&target.config).unwrap_or(Value::Null);
        let summary = config_summary(&target.kind, &config);
        let label = kind_label(&target.kind);
        let label_en = kind_label_en(&target.kind);
        let name_suffix_zh = if target.name.is_empty() { "" } else { " · " };
        let name_suffix_en = if target.name.is_empty() { "" } else { " · " };
        match outcome {
            Ok(detail) => {
                db::log_event(
                    &self.db,
                    None,
                    "info",
                    &format!(
                        "证书已同步到{label}：{domain}（{summary}）{name_suffix_zh}{}",
                        target.name
                    ),
                    &format!(
                        "Certificate synced to {label_en}: {domain} ({summary}){name_suffix_en}{}",
                        target.name
                    ),
                )
                .await;
                if !detail.is_empty() {
                    info!(%domain, kind = %target.kind, detail, "证书同步成功");
                }
            }
            Err(err) => {
                db::log_event(
                    &self.db,
                    None,
                    "error",
                    &format!("证书同步失败：{label}（{domain} / {summary}）：{err}"),
                    &format!("Certificate sync failed: {label_en} ({domain} / {summary}): {err}"),
                )
                .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalize_kind_aliases_and_rejects_unknown() {
        assert_eq!(normalize_kind("aliyun_cdn").unwrap(), KIND_ALIYUN_CDN);
        assert_eq!(normalize_kind(" TX_CLB ").unwrap(), KIND_TENCENT_CLB);
        assert!(normalize_kind("cloudflare").is_err());
    }

    #[test]
    fn validate_cdn_target() {
        let target = validate_target(
            "aliyun_cdn",
            " 主站 CDN ",
            true,
            &json!({ "domain": "Static.Example.COM" }),
        )
        .unwrap();
        assert_eq!(target.kind, KIND_ALIYUN_CDN);
        assert_eq!(target.name, "主站 CDN");
        assert_eq!(target.config["domain"], "static.example.com");
        assert_eq!(
            config_summary(&target.kind, &target.config),
            "static.example.com"
        );
        // 未知字段 / 非法域名
        assert!(
            validate_target("aliyun_cdn", "", true, &json!({ "domain": "bad domain" })).is_err()
        );
        assert!(
            validate_target(
                "aliyun_cdn",
                "",
                true,
                &json!({ "domain": "a.com", "x": 1 })
            )
            .is_err()
        );
    }

    #[test]
    fn validate_slb_and_clb_targets() {
        let slb = validate_target(
            "aliyun_slb",
            "",
            true,
            &json!({ "region_id": "cn-hangzhou", "load_balancer_id": "lb-abc123", "listener_port": 443 }),
        )
        .unwrap();
        assert_eq!(slb.config["listener_port"], 443);
        assert!(validate_target(
            "aliyun_slb",
            "",
            true,
            &json!({ "region_id": "cn hangzhou", "load_balancer_id": "lb-abc123", "listener_port": 443 })
        )
        .is_err());
        assert!(validate_target(
            "aliyun_slb",
            "",
            true,
            &json!({ "region_id": "cn-hangzhou", "load_balancer_id": "lb-abc123", "listener_port": 0 })
        )
        .is_err());

        let clb = validate_target(
            "tencent_clb",
            "游戏服",
            true,
            &json!({ "region": "ap-guangzhou", "load_balancer_id": "lb-123", "listener_id": "lbl-456" }),
        )
        .unwrap();
        assert_eq!(
            config_summary(&clb.kind, &clb.config),
            "ap-guangzhou / lb-123 / lbl-456"
        );
        assert!(
            validate_target(
                "tencent_clb",
                "",
                true,
                &json!({ "region": "ap-guangzhou", "load_balancer_id": "lb-123" })
            )
            .is_err()
        );
    }
}

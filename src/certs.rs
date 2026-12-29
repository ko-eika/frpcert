//! 证书签发 / 续签管理：把 [`CertProvider`] 接到数据库与 frpc 上（PLAN §7.2 / M3）。
//!
//! - 每个域名一把互斥锁，同一域名同一时刻只会有一次签发；签发期间 `is_issuing` 为真（对外显示 `issuing`）。
//! - 成功：provider 负责原子写证书文件；这里更新 `domains`（`cert_not_after` / `last_renew_at` / 清 `last_error`）、
//!   写事件，并在 frpc 可用时应用一次配置。
//! - 失败：**不删除旧证书文件**，只写 `last_error` 与 error 事件。
//! - 没有配置任何 DNS 服务商凭证（`provider = None`）时：后台触发与调度器都直接跳过，
//!   不会给域名写错误；手动续签接口会返回明确提示。
//! - 调度器：`spawn_scheduler` 延迟首轮后按系统设置里的检查间隔检查启用的域名
//!   （保存新的间隔后立即唤醒并按新间隔计时）；
//!   缺证书 / 已过期 / 剩余天数 ≤ 阈值 / 上次失败 / SAN 不覆盖期望域名 时触发签发。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use tokio::sync::{Mutex as AsyncMutex, Notify};
use tracing::{debug, info, warn};

use crate::acme::{CertError, CertProvider, DnsProviderKind, IssueRequest, IssuedCert};
use crate::config::Config;
use crate::db::{self, Db};
use crate::deploy::DeployManager;
use crate::domains::{self, DomainRow};
use crate::frpc::FrpcManager;
use crate::settings::Settings;

/// DNS-01 记录传播等待上限。
const PROPAGATION_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone)]
pub struct CertManager {
    inner: Arc<Inner>,
}

struct Inner {
    db: Db,
    config: Arc<Config>,
    frpc: FrpcManager,
    deploy: DeployManager,
    provider: RwLock<Option<Arc<dyn CertProvider>>>,
    /// 由调用方注入的固定 provider（测试用 Mock）：保存云凭证时不替换。
    provider_replaceable: bool,
    /// 正在签发的域名（驱动 `cert.status = "issuing"`，也用于去重）。
    issuing: StdMutex<HashSet<String>>,
    /// 每个域名一把互斥锁（串行化同一域名的签发）。
    locks: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    /// 设置变化（如检查间隔）时唤醒调度器重新读取间隔。
    settings_notify: Notify,
}

impl CertManager {
    pub fn new(
        db: Db,
        config: Arc<Config>,
        frpc: FrpcManager,
        provider: Option<Arc<dyn CertProvider>>,
        deploy: DeployManager,
        provider_replaceable: bool,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                config,
                frpc,
                deploy,
                provider: RwLock::new(provider),
                provider_replaceable,
                issuing: StdMutex::new(HashSet::new()),
                locks: StdMutex::new(HashMap::new()),
                settings_notify: Notify::new(),
            }),
        }
    }

    /// 是否配置了可用的签发实现（至少一个 DNS 服务商凭证齐全且客户端初始化成功）。
    pub fn has_provider(&self) -> bool {
        self.inner
            .provider
            .read()
            .expect("provider 锁未被污染")
            .is_some()
    }

    /// 替换签发实现（保存云平台凭证后调用，立即生效）；注入的固定 provider 不会被替换。
    pub fn set_provider(&self, provider: Option<Arc<dyn CertProvider>>) {
        if !self.inner.provider_replaceable {
            return;
        }
        *self.inner.provider.write().expect("provider 锁未被污染") = provider;
    }

    fn provider(&self) -> Option<Arc<dyn CertProvider>> {
        self.inner
            .provider
            .read()
            .expect("provider 锁未被污染")
            .clone()
    }

    /// 设置变化后唤醒调度器，让它按新的检查间隔等待。
    pub fn notify_settings_changed(&self) {
        self.inner.settings_notify.notify_one();
    }

    /// 后台立即跑一轮调度检查（保存云凭证后调用，让已有但缺证书的域名尽快签发）。
    pub fn spawn_due_check(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            let triggered = this.scheduler_pass(Utc::now()).await;
            if !triggered.is_empty() {
                info!(?triggered, "配置更新后调度器触发证书签发");
            }
        });
    }

    /// 该域名当前是否正在签发（供状态显示 `issuing`）。
    pub fn is_issuing(&self, domain: &str) -> bool {
        self.inner
            .issuing
            .lock()
            .expect("issuing 锁未被污染")
            .contains(domain)
    }

    fn try_mark_issuing(&self, domain: &str) -> bool {
        self.inner
            .issuing
            .lock()
            .expect("issuing 锁未被污染")
            .insert(domain.to_string())
    }

    fn unmark_issuing(&self, domain: &str) {
        self.inner
            .issuing
            .lock()
            .expect("issuing 锁未被污染")
            .remove(domain);
    }

    fn domain_lock(&self, domain: &str) -> Arc<AsyncMutex<()>> {
        self.inner
            .locks
            .lock()
            .expect("locks 锁未被污染")
            .entry(domain.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    /// 等待该域名正在进行的签发结束（没有进行中的任务时立即返回）。
    pub async fn wait_idle(&self, domain: &str) {
        let lock = self.domain_lock(domain);
        let _guard = lock.lock().await;
    }

    /// 后台触发签发 / 续签（不等待结果）。
    ///
    /// 返回 `false` 的情况：未配置 provider、域名不存在、或该域名已经在签发中。
    pub async fn trigger(&self, domain_id: i64) -> bool {
        if !self.has_provider() {
            return false;
        }
        let Ok(Some(row)) = domains::get(&self.inner.db, domain_id).await else {
            return false;
        };
        // 自定义上传证书由管理员手工维护，不参与自动签发/续签。
        if row.cert_source == domains::CERT_SOURCE_UPLOAD {
            return false;
        }
        if !self.try_mark_issuing(&row.domain) {
            return false;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let lock = this.domain_lock(&row.domain);
            let _guard = lock.lock().await;
            let issued = this.do_issue(&row).await;
            // 先落库（finish）再取消 issuing 标记：对外在签发期间一直显示 issuing，
            // 取消标记时 cert_not_after / last_renew_at / last_error 都已写好。
            let _ = this.finish(&row, issued).await;
            this.unmark_issuing(&row.domain);
        });
        true
    }

    /// 同步执行一次签发 / 续签（调度器与测试用）；失败也会写 `last_error` 与事件。
    pub async fn issue_domain(&self, domain_id: i64) -> Result<IssuedCert, CertError> {
        let row = match domains::get(&self.inner.db, domain_id).await {
            Ok(Some(row)) => row,
            Ok(None) => {
                return Err(CertError::Other(format!("域名 id={domain_id} 不存在")));
            }
            Err(err) => {
                return Err(CertError::Other(format!("读取域名失败：{err}")));
            }
        };
        if row.cert_source == domains::CERT_SOURCE_UPLOAD {
            return Err(CertError::Other(
                "该域名使用自定义上传证书，不支持自动签发/续签".into(),
            ));
        }
        let lock = self.domain_lock(&row.domain);
        let _guard = lock.lock().await;
        self.try_mark_issuing(&row.domain);
        let issued = self.do_issue(&row).await;
        let result = self.finish(&row, issued).await;
        self.unmark_issuing(&row.domain);
        result
    }

    /// 真正调用 provider；不碰数据库状态（由 [`finish`](Self::finish) 处理）。
    async fn do_issue(&self, row: &DomainRow) -> Result<IssuedCert, CertError> {
        let Some(provider) = self.provider() else {
            return Err(CertError::Other(
                "未配置 DNS API 凭证（请在「系统设置 → 云平台 API 凭证」填写阿里云 AK/SK 或腾讯云 SecretId/SecretKey），无法签发证书".into(),
            ));
        };
        let settings = Settings::load(&self.inner.db, &self.inner.config)
            .await
            .map_err(|err| CertError::Other(format!("读取设置失败：{err}")))?;
        let extra_domains: Vec<String> = row
            .extra_domains
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        let request = IssueRequest {
            domain: row.domain.clone(),
            extra_domains,
            out_dir: domains::cert_dir(&self.inner.config.data_dir, &row.domain),
            staging: settings.acme_staging,
            email: if settings.acme_email.is_empty() {
                None
            } else {
                Some(settings.acme_email.clone())
            },
            propagation_timeout: PROPAGATION_TIMEOUT,
            dns_provider: DnsProviderKind::parse(&row.dns_provider),
        };
        info!(
            domain = %row.domain,
            staging = request.staging,
            dns_provider = request.dns_provider.as_str(),
            extra = %request.extra_domains.join(","),
            "开始签发/续签证书"
        );
        provider.issue(&request).await
    }

    /// 处理签发结果：成功写数据库、事件并应用 frpc；失败写 `last_error` 与 error 事件（不删旧证书）。
    async fn finish(
        &self,
        row: &DomainRow,
        result: Result<IssuedCert, CertError>,
    ) -> Result<IssuedCert, CertError> {
        match result {
            Ok(cert) => {
                let not_after = cert.not_after.to_rfc3339_opts(SecondsFormat::Secs, true);
                let renewed_at = db::now_iso();
                if let Err(err) =
                    domains::record_issued(&self.inner.db, row.id, &not_after, &renewed_at).await
                {
                    warn!(domain = %row.domain, %err, "写入证书到期时间失败");
                }
                db::log_event(
                    &self.inner.db,
                    Some(row.id),
                    "info",
                    &format!(
                        "证书签发成功：{}（颁发者 {}，有效期至 {not_after}）",
                        row.domain, cert.issuer
                    ),
                    &format!(
                        "Certificate issued: {} (issuer {}, valid until {not_after})",
                        row.domain, cert.issuer
                    ),
                )
                .await;
                // 证书就绪后把域名纳入 frpc 配置（frpc 不可用时只是记录状态，不影响签发结果）
                if self.inner.frpc.status().installed
                    && let Err(err) = self.inner.frpc.apply().await
                {
                    warn!(domain = %row.domain, %err, "证书签发后应用 frpc 配置未成功");
                }
                // 证书就绪后按配置同步到云平台（没有同步目标时直接返回，不影响签发结果）
                let results = self.inner.deploy.sync_domain(row.id).await;
                if !results.is_empty() {
                    info!(
                        domain = %row.domain,
                        ok = results.iter().filter(|r| r.ok).count(),
                        failed = results.iter().filter(|r| !r.ok).count(),
                        "证书签发后同步到云平台完成"
                    );
                }
                Ok(cert)
            }
            Err(err) => {
                let message = err.to_string();
                warn!(domain = %row.domain, error = %message, "证书签发失败（旧证书保留）");
                if let Err(db_err) = domains::record_error(&self.inner.db, row.id, &message).await {
                    warn!(domain = %row.domain, %db_err, "写入证书错误信息失败");
                }
                db::log_event(
                    &self.inner.db,
                    Some(row.id),
                    "error",
                    &format!("证书签发失败：{}（{message}）", row.domain),
                    &format!("Certificate issuance failed: {} ({message})", row.domain),
                )
                .await;
                Err(err)
            }
        }
    }

    /// 调度器一轮检查：对需要证书的启用域名后台触发签发，返回本轮触发的域名 id 列表。
    /// 同时检查启用域名的证书是否进入到期提醒窗口（剩余 ≤ [`EXPIRY_REMINDER_DAYS`] 天），
    /// 每个域名 23 小时内最多写一条 `warn` 事件（会触发 Webhook 通知）；到期提醒不依赖签发 provider。
    pub async fn scheduler_pass(&self, now: DateTime<Utc>) -> Vec<i64> {
        let settings = match Settings::load(&self.inner.db, &self.inner.config).await {
            Ok(settings) => settings,
            Err(err) => {
                warn!(%err, "调度器读取设置失败");
                return Vec::new();
            }
        };
        let rows = match domains::list(&self.inner.db).await {
            Ok(rows) => rows,
            Err(err) => {
                warn!(%err, "调度器读取域名失败");
                return Vec::new();
            }
        };
        self.remind_expiring(&rows, settings.renew_days_before, now)
            .await;
        if !self.has_provider() {
            debug!("未配置证书 provider，跳过本轮签发检查");
            return Vec::new();
        }
        let mut triggered = Vec::new();
        for row in &rows {
            if row.enabled == 0 {
                continue;
            }
            if !needs_issue(
                row,
                &self.inner.config.data_dir,
                settings.renew_days_before,
                now,
            ) {
                continue;
            }
            if self.trigger(row.id).await {
                triggered.push(row.id);
            }
        }
        triggered
    }

    /// 证书到期提醒：启用域名剩余天数 ≤ 7 天（含已过期）时写 `warn` 事件，同一域名 23 小时内只写一次。
    async fn remind_expiring(&self, rows: &[DomainRow], renew_days: i64, now: DateTime<Utc>) {
        let cutoff = (now - chrono::Duration::hours(23)).to_rfc3339_opts(SecondsFormat::Secs, true);
        for row in rows {
            if row.enabled == 0 {
                continue;
            }
            let info = domains::cert_info(row, &self.inner.config.data_dir, renew_days, now);
            let Some(days_left) = info.days_left else {
                continue;
            };
            if days_left > crate::settings::EXPIRY_REMINDER_DAYS {
                continue;
            }
            let prefix = format!("证书到期提醒：{}", row.domain);
            let recent: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM events \
                 WHERE level = 'warn' AND message LIKE ? AND created_at >= ?",
            )
            .bind(format!("{prefix}%"))
            .bind(&cutoff)
            .fetch_one(&self.inner.db)
            .await
            .unwrap_or(0);
            if recent > 0 {
                continue;
            }
            let expiry = info.not_after.clone().unwrap_or_else(|| "未知".to_string());
            let message = if days_left < 0 {
                format!("{prefix} 已过期（到期时间 {expiry}），请尽快处理")
            } else if days_left == 0 {
                format!("{prefix} 今天到期（到期时间 {expiry}），请尽快处理")
            } else {
                format!("{prefix} 即将到期（剩余 {days_left} 天，到期时间 {expiry}）")
            };
            let message_en = if days_left < 0 {
                format!(
                    "Certificate expiry reminder: {} has expired (expires {expiry}), please take action",
                    row.domain
                )
            } else if days_left == 0 {
                format!(
                    "Certificate expiry reminder: {} expires today (expires {expiry}), please take action",
                    row.domain
                )
            } else {
                format!(
                    "Certificate expiry reminder: {} expires soon ({days_left} day(s) left, expires {expiry})",
                    row.domain
                )
            };
            db::log_event(&self.inner.db, Some(row.id), "warn", &message, &message_en).await;
        }
    }

    /// 当前生效的检查间隔（来自系统设置，读取失败时用默认值）。
    async fn check_interval(&self) -> Duration {
        match Settings::load(&self.inner.db, &self.inner.config).await {
            Ok(settings) => Duration::from_secs(settings.check_interval_secs.max(1) as u64),
            Err(err) => {
                warn!(%err, "读取设置失败，检查间隔回落默认值");
                Duration::from_secs(crate::settings::DEFAULT_CHECK_INTERVAL_SECS.max(1) as u64)
            }
        }
    }

    /// 启动后台调度：`initial_delay` 后跑第一轮，之后按系统设置里的检查间隔运行；
    /// 间隔保存后通过 `notify_settings_changed` 唤醒并按新间隔重新计时。
    pub fn spawn_scheduler(&self, initial_delay: Duration) {
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(initial_delay).await;
            loop {
                let triggered = this.scheduler_pass(Utc::now()).await;
                if !triggered.is_empty() {
                    info!(?triggered, "调度器触发证书签发");
                }
                let mut interval = this.check_interval().await;
                let mut deadline = tokio::time::Instant::now() + interval;
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep_until(deadline) => break,
                        _ = this.inner.settings_notify.notified() => {
                            let next = this.check_interval().await;
                            if next != interval {
                                interval = next;
                                deadline = tokio::time::Instant::now() + interval;
                            }
                        }
                    }
                }
            }
        });
    }
}

/// 该域名是否需要（重新）签发：
///
/// - 证书文件（`fullchain.pem` / `privkey.pem`）不存在；
/// - 证书状态为 `missing` / `expiring` / `expired` / `error`（`error` = 上次失败，继续重试）；
/// - 证书 SAN 没有覆盖「主域名 + 附加域名」（附加域名改过）。
///
/// 其余情况（有效且 SAN 匹配、或已过期/即将过期）由 [`cert_info`](domains::cert_info) 判断。
pub(crate) fn needs_issue(
    row: &DomainRow,
    data_dir: &Path,
    renew_days: i64,
    now: DateTime<Utc>,
) -> bool {
    // 自定义上传的证书不自动续签（过没过期都由管理员重新上传）。
    if row.cert_source == domains::CERT_SOURCE_UPLOAD {
        return false;
    }
    let cert_dir = domains::cert_dir(data_dir, &row.domain);
    let has_files =
        cert_dir.join("fullchain.pem").is_file() && cert_dir.join("privkey.pem").is_file();
    if !has_files {
        return true;
    }
    let info = domains::cert_info(row, data_dir, renew_days, now);
    if matches!(
        info.status.as_str(),
        domains::CERT_STATUS_MISSING
            | domains::CERT_STATUS_EXPIRING
            | domains::CERT_STATUS_EXPIRED
            | domains::CERT_STATUS_ERROR
    ) {
        return true;
    }
    let mut expected = vec![row.domain.clone()];
    expected.extend(
        row.extra_domains
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string),
    );
    !expected
        .iter()
        .all(|name| info.san.iter().any(|san| san.eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(domain: &str, extra: &str, last_error: Option<&str>) -> DomainRow {
        DomainRow {
            id: 1,
            domain: domain.into(),
            extra_domains: extra.into(),
            proxy_name: String::new(),
            dns_provider: "aliyun".into(),
            local_addr: "127.0.0.1:8080".into(),
            host_header_rewrite: String::new(),
            enabled: 1,
            cert_source: "acme".into(),
            cert_not_after: None,
            last_renew_at: None,
            last_error: last_error.map(str::to_string),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    /// 往 `<data_dir>/certs/<domain>/` 写一张自签证书（带指定 SAN 与有效期）。
    fn write_cert(
        data_dir: &Path,
        domain: &str,
        sans: &[&str],
        not_before: (i32, u8, u8),
        not_after: (i32, u8, u8),
    ) {
        let dir = domains::cert_dir(data_dir, domain);
        std::fs::create_dir_all(&dir).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params =
            rcgen::CertificateParams::new(sans.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .unwrap();
        params.not_before = rcgen::date_time_ymd(not_before.0, not_before.1, not_before.2);
        params.not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);
        let pem = params.self_signed(&key).unwrap().pem();
        std::fs::write(dir.join("fullchain.pem"), &pem).unwrap();
        std::fs::write(dir.join("cert.pem"), &pem).unwrap();
        std::fs::write(dir.join("privkey.pem"), key.serialize_pem()).unwrap();
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-26T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn needs_issue_when_cert_files_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(needs_issue(
            &row("a.example.com", "", None),
            dir.path(),
            30,
            now()
        ));
    }

    #[test]
    fn needs_issue_when_san_does_not_cover_expected_names() {
        let dir = tempfile::tempdir().unwrap();
        // 证书只覆盖主域名，但域名配置里有附加 SAN
        write_cert(
            dir.path(),
            "a.example.com",
            &["a.example.com"],
            (2026, 1, 1),
            (2027, 12, 1),
        );
        assert!(needs_issue(
            &row("a.example.com", "*.a.example.com", None),
            dir.path(),
            30,
            now()
        ));
        // 覆盖了主域名 + 附加域名 → 不需要重签
        write_cert(
            dir.path(),
            "b.example.com",
            &["b.example.com", "*.b.example.com"],
            (2026, 1, 1),
            (2027, 12, 1),
        );
        assert!(!needs_issue(
            &row("b.example.com", "*.b.example.com", None),
            dir.path(),
            30,
            now()
        ));
    }

    #[test]
    fn needs_issue_for_expiring_expired_and_errored_certs() {
        let dir = tempfile::tempdir().unwrap();
        // 即将过期：2027-01-01 到期，距 2026-12-26 只有 6 天 ≤ 30
        write_cert(
            dir.path(),
            "expiring.example.com",
            &["expiring.example.com"],
            (2026, 1, 1),
            (2027, 1, 1),
        );
        assert!(needs_issue(
            &row("expiring.example.com", "", None),
            dir.path(),
            30,
            now()
        ));
        // 已过期
        write_cert(
            dir.path(),
            "expired.example.com",
            &["expired.example.com"],
            (2025, 1, 1),
            (2026, 12, 1),
        );
        assert!(needs_issue(
            &row("expired.example.com", "", None),
            dir.path(),
            30,
            now()
        ));
        // 证书有效但上次签发/续签失败 → 继续重试
        write_cert(
            dir.path(),
            "errored.example.com",
            &["errored.example.com"],
            (2026, 1, 1),
            (2027, 12, 1),
        );
        assert!(needs_issue(
            &row("errored.example.com", "", Some("上次续签失败")),
            dir.path(),
            30,
            now()
        ));
        // 有效且 SAN 匹配、无错误 → 不触发
        write_cert(
            dir.path(),
            "ok.example.com",
            &["ok.example.com"],
            (2026, 1, 1),
            (2027, 12, 1),
        );
        assert!(!needs_issue(
            &row("ok.example.com", "", None),
            dir.path(),
            30,
            now()
        ));
    }

    #[test]
    fn uploaded_cert_is_never_auto_renewed() {
        let dir = tempfile::tempdir().unwrap();
        // 自定义上传：即使证书缺失 / 已过期 / 有错误，调度器也不触发签发
        for (domain, cert) in [
            ("missing.example.com", None),
            ("expired.example.com", Some(((2025, 1, 1), (2026, 12, 1)))),
        ] {
            if let Some((nb, na)) = cert {
                write_cert(dir.path(), domain, &[domain], nb, na);
            }
            let mut uploaded = row(domain, "", Some("域名变更，请重新上传"));
            uploaded.cert_source = domains::CERT_SOURCE_UPLOAD.into();
            assert!(!needs_issue(&uploaded, dir.path(), 30, now()));
            // 同一条记录如果是 acme 来源则应触发
            let mut acme = uploaded.clone();
            acme.cert_source = domains::CERT_SOURCE_ACME.into();
            assert!(needs_issue(&acme, dir.path(), 30, now()));
        }
    }
}

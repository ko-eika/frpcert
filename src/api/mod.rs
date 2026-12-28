//! HTTP API 路由、共享状态、统一错误格式与鉴权提取器。

pub mod auth;
pub mod deploy;
pub mod domains;
pub mod events;
pub mod frpc;
pub mod nginx;
pub mod notify;
pub mod overview;
pub mod settings;
pub mod static_assets;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde_json::json;
use tracing::warn;

use crate::acme::alidns::AliyunDns;
use crate::acme::dnspod::TencentDns;
use crate::acme::instant::InstantAcmeProvider;
use crate::acme::{CertProvider, DnsChallenge, DnsProviderKind};
use crate::auth::{
    CSRF_HEADER, LoginLimiter, SESSION_COOKIE, SessionClaims, constant_time_eq, cookie_value,
    resolve_admin_password, verify_session,
};
use crate::certs::CertManager;
use crate::config::Config;
use crate::db::Db;
use crate::deploy::DeployManager;
use crate::frpc::FrpcManager;
use crate::nginx::NginxManager;
use crate::notify::Notifier;
use crate::settings::{CloudCredentials, Settings};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: Db,
    pub password_hash: Arc<String>,
    pub limiter: Arc<LoginLimiter>,
    pub started_at: DateTime<Utc>,
    pub frpc: FrpcManager,
    pub nginx: NginxManager,
    pub certs: CertManager,
    pub deploy: DeployManager,
    /// Webhook 通知器（后台轮询由 `main` 启动；接口层用于「发送测试通知」）。
    pub notifier: Notifier,
}

impl AppState {
    /// 构建共享状态：确定管理员密码哈希；云 API 凭证只来自系统设置，启动时先以未配置状态初始化，
    /// 随后由 [`apply_cloud_settings`](Self::apply_cloud_settings) 载入系统设置里的凭证。
    pub fn new(config: Config, db: Db) -> anyhow::Result<Self> {
        let provider = build_provider(&CloudCredentials::default(), &config.data_dir);
        Self::build(config, db, provider, true, None, None)
    }

    /// 与 [`new`](Self::new) 相同，但可以注入自定义的 [`CertProvider`]（测试用 Mock）。
    pub fn with_provider(
        config: Config,
        db: Db,
        provider: Option<Arc<dyn CertProvider>>,
    ) -> anyhow::Result<Self> {
        Self::with_provider_and_deployer(config, db, provider, None)
    }

    /// 与 `with_provider` 相同，但允许注入自定义的 [`DeployManager`]（集成测试里换 Mock 部署器）。
    pub fn with_provider_and_deployer(
        config: Config,
        db: Db,
        provider: Option<Arc<dyn CertProvider>>,
        deploy: Option<DeployManager>,
    ) -> anyhow::Result<Self> {
        // 注入的 provider 固定不变；未注入时允许随云凭证更新重建。
        let provider_replaceable = provider.is_none();
        Self::build(config, db, provider, provider_replaceable, deploy, None)
    }

    /// 测试用：注入 nginx 可执行文件路径（行为测试里用假 nginx 脚本）。
    pub fn with_provider_and_nginx_bin(
        config: Config,
        db: Db,
        provider: Option<Arc<dyn CertProvider>>,
        nginx_bin: PathBuf,
    ) -> anyhow::Result<Self> {
        let provider_replaceable = provider.is_none();
        Self::build(
            config,
            db,
            provider,
            provider_replaceable,
            None,
            Some(nginx_bin),
        )
    }

    fn build(
        config: Config,
        db: Db,
        provider: Option<Arc<dyn CertProvider>>,
        provider_replaceable: bool,
        deploy: Option<DeployManager>,
        nginx_bin: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        // `ADMIN_PASSWORD` 支持 `{argon2}` 哈希、`{noop}` / 无前缀明文；明文在这里现场哈希，
        // 之后内存里只有 argon2 PHC 哈希（配置错误在启动时就暴露）。
        let password_hash = resolve_admin_password(&config.admin_password)
            .map_err(|err| anyhow::anyhow!("ADMIN_PASSWORD 不合法：{err}"))?;
        let config = Arc::new(config);
        let frpc = FrpcManager::start(&config, db.clone());
        let nginx = match nginx_bin {
            Some(bin) => NginxManager::start_with_bin(&config, db.clone(), bin),
            None => NginxManager::start(&config, db.clone()),
        };
        let deploy = deploy.unwrap_or_else(|| DeployManager::new(db.clone(), config.clone()));
        let certs = CertManager::new(
            db.clone(),
            config.clone(),
            frpc.clone(),
            provider,
            deploy.clone(),
            provider_replaceable,
        );
        let notifier = Notifier::new(db.clone());
        Ok(Self {
            config,
            db,
            password_hash: Arc::new(password_hash),
            limiter: Arc::new(LoginLimiter::new()),
            started_at: Utc::now(),
            frpc,
            nginx,
            certs,
            deploy,
            notifier,
        })
    }

    /// 按系统设置里的凭证重建签发实现与部署器；保存凭证后立即生效，无需重启。
    pub fn apply_cloud_settings(&self, settings: &Settings) {
        let creds = settings.effective_cloud();
        self.certs
            .set_provider(build_provider(&creds, &self.config.data_dir));
        self.deploy.set_credentials(&creds);
        if creds.aliyun.is_none() {
            warn!(
                "未配置阿里云 API 凭证：阿里云云解析的 DNS-01 自动签发与阿里云 CDN/SLB 同步暂不可用（可在「系统设置 → 云平台 API 凭证」填写）"
            );
        }
        if creds.tencent.is_none() {
            warn!(
                "未配置腾讯云 API 凭证：腾讯云 DNSPod 自动签发与腾讯云 CDN/CLB 同步暂不可用（可在「系统设置 → 云平台 API 凭证」填写）"
            );
        }
    }

    /// 后台触发一次 frpc 配置应用（域名 / 设置变化后调用）；结果写入 last_apply 与事件日志。
    pub fn trigger_apply(&self) {
        let frpc = self.frpc.clone();
        tokio::spawn(async move {
            if let Err(err) = frpc.apply().await {
                warn!(%err, "自动应用 frpc 配置未成功");
            }
        });
    }

    /// 后台触发一次 nginx 配置应用（域名删除 / 改名等间接影响时调用）。
    pub fn trigger_nginx_apply(&self) {
        let nginx = self.nginx.clone();
        tokio::spawn(async move {
            if let Err(err) = nginx.apply().await {
                warn!(%err, "自动应用 nginx 配置未成功");
            }
        });
    }

    /// 当前生效的提前续签天数（系统设置里可改，默认 30 天）。
    pub async fn renew_days(&self) -> i64 {
        match Settings::load(&self.db, &self.config).await {
            Ok(settings) => settings.renew_days_before,
            Err(err) => {
                warn!(%err, "读取设置失败，续签天数回落到默认值");
                crate::settings::DEFAULT_RENEW_DAYS
            }
        }
    }

    /// 设置视图：补上真实的证书签发可用状态（至少一个 DNS 服务商凭证齐全且客户端初始化成功）。
    pub fn settings_view(&self, settings: &Settings) -> crate::settings::SettingsView {
        let mut view = settings.view(&self.config);
        view.env.cert_provider_ready = self.certs.has_provider();
        view
    }
}

/// 按生效凭证构造签发实现（阿里云云解析 / 腾讯云 DNSPod 可同时可用）；
/// 一个都没配置时返回 `None`（签发不可用，其余功能正常）。
fn build_provider(creds: &CloudCredentials, data_dir: &Path) -> Option<Arc<dyn CertProvider>> {
    let mut providers: HashMap<DnsProviderKind, Arc<dyn DnsChallenge>> = HashMap::new();
    if let Some((key, secret)) = creds.aliyun.as_ref() {
        match AliyunDns::new(key.clone(), secret.clone()) {
            Ok(dns) => {
                providers.insert(DnsProviderKind::Aliyun, Arc::new(dns));
            }
            Err(err) => warn!(%err, "初始化阿里云 DNS 客户端失败，阿里云云解析的 DNS-01 暂不可用"),
        }
    }
    if let Some((id, key)) = creds.tencent.as_ref() {
        match TencentDns::new(id.clone(), key.clone()) {
            Ok(dns) => {
                providers.insert(DnsProviderKind::Tencent, Arc::new(dns));
            }
            Err(err) => warn!(%err, "初始化腾讯云 DNSPod 客户端失败，腾讯云 DNS-01 暂不可用"),
        }
    }
    if providers.is_empty() {
        return None;
    }
    Some(Arc::new(InstantAcmeProvider::new(
        providers,
        data_dir.join("acme"),
    )))
}

pub fn router(state: AppState) -> Router {
    let base_path = state.config.base_path.clone();
    let inner = Router::new()
        .route("/api/healthz", get(healthz))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route("/api/overview", get(overview::overview))
        .route("/api/domains", get(domains::list).post(domains::create))
        .route(
            "/api/domains/{id}",
            put(domains::update).delete(domains::delete),
        )
        .route(
            "/api/domains/{id}/cert",
            get(domains::cert).put(domains::upload_cert),
        )
        .route("/api/domains/{id}/renew", post(domains::renew))
        .route("/api/domains/{id}/enabled", put(domains::toggle_enabled))
        .route(
            "/api/domains/{id}/targets",
            get(deploy::list).post(deploy::create),
        )
        .route(
            "/api/domains/{id}/targets/{target_id}",
            put(deploy::update).delete(deploy::delete),
        )
        .route("/api/domains/{id}/deploy", post(deploy::sync))
        .route("/api/settings", get(settings::get).put(settings::update))
        .route("/api/notify/test", post(notify::test))
        .route("/api/events", get(events::list))
        .route("/api/frpc/status", get(frpc::status))
        .route("/api/frpc/apply", post(frpc::apply))
        .route("/api/frpc/restart", post(frpc::restart))
        .route(
            "/api/frpc/config",
            get(frpc::config).put(frpc::update_config),
        )
        .route(
            "/api/frpc/proxies",
            get(frpc::list_proxies).post(frpc::create_proxy),
        )
        .route(
            "/api/frpc/proxies/{id}",
            put(frpc::update_proxy).delete(frpc::delete_proxy),
        )
        .route("/api/frpc/versions", get(frpc::versions))
        .route(
            "/api/frpc/versions/available",
            get(frpc::available_versions),
        )
        .route("/api/frpc/versions/download", post(frpc::download))
        .route("/api/frpc/versions/{version}", delete(frpc::delete_version))
        .route("/api/nginx/versions", get(nginx::versions))
        .route(
            "/api/nginx/versions/available",
            get(nginx::available_versions),
        )
        .route(
            "/api/nginx/versions/download",
            post(nginx::download_version),
        )
        .route(
            "/api/nginx/versions/{version}",
            delete(nginx::delete_version),
        )
        .route("/api/nginx/version", put(nginx::set_version))
        .route("/api/nginx/download-bases", put(nginx::set_download_bases))
        .route("/api/nginx/status", get(nginx::status))
        .route("/api/nginx/enabled", put(nginx::set_enabled))
        .route("/api/nginx/http-port", put(nginx::set_http_port))
        .route("/api/nginx/apply", post(nginx::apply))
        .route("/api/nginx/restart", post(nginx::restart))
        .route("/api/nginx/config", get(nginx::config))
        .route("/api/nginx/logs", get(nginx::logs))
        .route(
            "/api/nginx/sites",
            get(nginx::list_sites).post(nginx::create_site),
        )
        .route(
            "/api/nginx/sites/{id}",
            put(nginx::update_site).delete(nginx::delete_site),
        )
        .route("/api/nginx/sites/{id}/enabled", put(nginx::toggle_site))
        .route(
            "/api/nginx/streams",
            get(nginx::list_streams).post(nginx::create_stream),
        )
        .route(
            "/api/nginx/streams/{id}",
            put(nginx::update_stream).delete(nginx::delete_stream),
        )
        .route("/api/nginx/streams/{id}/enabled", put(nginx::toggle_stream))
        .fallback(static_assets::serve)
        .layer(axum::middleware::from_fn(security_headers))
        .layer(axum::middleware::from_fn(log_api_requests))
        .with_state(state);

    if base_path.is_empty() {
        return inner;
    }

    // 子路径部署（`BASE_PATH=/frpcert`）：整个面板（API + 内嵌前端）挂到前缀下，
    // 前端 index.html 会被注入 `<base href="/frpcert/">`，资源与路由都按前缀解析。
    // 根路径只保留 `/api/healthz`，供容器健康检查与直连探活使用。
    // 注意：必须用 `nest_service`（而不是 `nest`）—— `nest` 只合并内层路由、会丢掉内层的 fallback，
    // 而前端 SPA 回退正是靠这个 fallback 实现的。
    Router::new()
        .route("/api/healthz", get(healthz))
        .nest_service(&base_path, inner)
        .fallback(root_not_found)
        .layer(axum::middleware::from_fn(security_headers))
}

async fn root_not_found(request: Request) -> Response {
    if request.uri().path().starts_with("/api/") {
        return ApiError::NotFound.into_response();
    }
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

async fn healthz() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "version": VERSION }))
}

/// 基础安全响应头：禁止内容嗅探、禁止被嵌入框架、不向外部来源泄漏 Referer。
async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

async fn log_api_requests(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let started = Instant::now();
    let response = next.run(request).await;
    if path.starts_with("/api/") {
        tracing::info!(
            %method,
            %path,
            status = response.status().as_u16(),
            ms = started.elapsed().as_millis() as u64,
            "api"
        );
    }
    response
}

/// 统一错误响应：`{"error":{"code":"...","message":"..."}}`。
#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    InvalidCredentials,
    Forbidden(&'static str),
    BadRequest(String),
    Conflict(String),
    TooManyRequests { retry_after: u64 },
    NotFound,
    Internal(anyhow::Error),
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Forbidden(_) => "forbidden",
            Self::BadRequest(_) => "bad_request",
            Self::Conflict(_) => "conflict",
            Self::TooManyRequests { .. } => "too_many_requests",
            Self::NotFound => "not_found",
            Self::Internal(_) => "internal_error",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Unauthorized => "未登录或会话已过期".into(),
            Self::InvalidCredentials => "用户名或密码错误".into(),
            Self::Forbidden(reason) => (*reason).into(),
            Self::BadRequest(reason) => reason.clone(),
            Self::Conflict(reason) => reason.clone(),
            Self::TooManyRequests { .. } => "登录失败次数过多，请稍后再试".into(),
            Self::NotFound => "资源不存在".into(),
            Self::Internal(_) => "服务器内部错误".into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Self::Internal(err) = &self {
            tracing::error!(error = %format!("{err:#}"), "接口内部错误");
        }
        let status = self.status();
        let mut response = (
            status,
            Json(json!({ "error": { "code": self.code(), "message": self.message() } })),
        )
            .into_response();
        if let Self::TooManyRequests { retry_after } = self
            && let Ok(value) = HeaderValue::from_str(&retry_after.to_string())
        {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        response
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        Self::Internal(err.into())
    }
}

/// 已登录管理员。作为提取器使用时会校验会话 Cookie；非 GET 请求还会校验 `X-CSRF-Token`。
#[derive(Debug, Clone)]
pub struct Authed {
    pub username: String,
    pub csrf: String,
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = cookie_value(&parts.headers, SESSION_COOKIE).ok_or(ApiError::Unauthorized)?;
        let claims: SessionClaims = verify_session(
            state.config.session_secret.as_bytes(),
            token,
            crate::auth::unix_now(),
        )
        .ok_or(ApiError::Unauthorized)?;
        if !constant_time_eq(claims.u.as_bytes(), state.config.admin_user.as_bytes()) {
            return Err(ApiError::Unauthorized);
        }
        if !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
            let provided = parts
                .headers
                .get(CSRF_HEADER)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("");
            if !constant_time_eq(provided.as_bytes(), claims.csrf.as_bytes()) {
                return Err(ApiError::Forbidden("CSRF 校验失败"));
            }
        }
        Ok(Self {
            username: claims.u,
            csrf: claims.csrf,
        })
    }
}

/// 测试与处理器共用的辅助：从 `Set-Cookie` 里取出 `frpcert_session=...` 的 Cookie 头值。
pub fn session_cookie_pair(set_cookie: &str) -> Option<String> {
    let first = set_cookie.split(';').next()?.trim();
    let (name, value) = first.split_once('=')?;
    (name == SESSION_COOKIE && !value.is_empty()).then(|| format!("{name}={value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_cookie_pair_extracts_cookie() {
        let header = "frpcert_session=abc.def; Path=/; HttpOnly; SameSite=Lax; Max-Age=43200";
        assert_eq!(
            session_cookie_pair(header).as_deref(),
            Some("frpcert_session=abc.def")
        );
        assert!(session_cookie_pair("frpcert_session=; Path=/; Max-Age=0").is_none());
        assert!(session_cookie_pair("other=x; Path=/").is_none());
        assert!(session_cookie_pair("garbage").is_none());
    }

    #[test]
    fn error_responses_use_uniform_shape() {
        let response = ApiError::InvalidCredentials.into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = ApiError::Forbidden("CSRF 校验失败").into_response();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = ApiError::TooManyRequests { retry_after: 42 }.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "42");
    }
}

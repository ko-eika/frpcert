//! 反代服务接口：开关 / 端口 / 应用 / 重启 / 配置预览 / 日志，HTTP 站点与 TCP 端口代理的 CRUD。

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{ApiError, AppState, Authed};
use crate::config::Config;
use crate::db;
use crate::nginx::{self as core, ValidatedStream};
use crate::settings::{self, Settings};

fn parse_payload<T: DeserializeOwned>(
    payload: Result<Json<T>, JsonRejection>,
) -> Result<T, ApiError> {
    match payload {
        Ok(Json(payload)) => Ok(payload),
        Err(rejection) => Err(ApiError::BadRequest(format!(
            "请求体不合法：{}",
            rejection.body_text()
        ))),
    }
}

fn default_enabled() -> bool {
    true
}

fn default_listen_addr() -> String {
    "127.0.0.1".to_string()
}

fn panel_port(config: &Config) -> Option<u16> {
    config
        .listen_addr
        .rsplit_once(':')
        .and_then(|(_, port)| port.trim().parse::<u16>().ok())
}

/// 端口不能与面板监听端口、frpc admin 端口冲突。
async fn ensure_port_not_reserved(
    state: &AppState,
    port: u16,
    label: &str,
) -> Result<(), ApiError> {
    if panel_port(&state.config) == Some(port) {
        return Err(ApiError::BadRequest(format!(
            "{label} {port} 与面板监听端口冲突，请换一个端口"
        )));
    }
    let settings = Settings::load(&state.db, &state.config).await?;
    if settings.frpc_admin_port_or_default() == port {
        return Err(ApiError::BadRequest(format!(
            "{label} {port} 与 frpc 内置管理端口冲突，请换一个端口"
        )));
    }
    Ok(())
}

async fn ensure_domain_exists(state: &AppState, domain: &str) -> Result<(), ApiError> {
    let rows = crate::domains::list(&state.db).await?;
    if rows.iter().any(|row| row.domain == domain) {
        Ok(())
    } else {
        Err(ApiError::BadRequest(format!(
            "域名 {domain} 尚未在「域名管理」中添加：Nginx 站点的域名必须来自已管理的域名（这样才有证书与 frpc 入口）"
        )))
    }
}

#[derive(Debug, Deserialize)]
pub struct EnabledPayload {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct HttpPortPayload {
    pub http_port: u16,
}

#[derive(Debug, Deserialize)]
pub struct SitePayload {
    pub domain: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub routes: Vec<core::NginxRoute>,
}

#[derive(Debug, Deserialize)]
pub struct StreamPayload {
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    pub listen_port: u16,
    pub upstream: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct LogQuery {
    pub kind: Option<String>,
    pub lines: Option<usize>,
}

// ── 状态 / 全局设置 ──────────────────────────────────────────────────

/// `GET /api/nginx/status`
pub async fn status(State(state): State<AppState>, _authed: Authed) -> Json<core::NginxStatus> {
    Json(state.nginx.status())
}

/// `PUT /api/nginx/enabled`：开启 / 关闭内置 nginx，立即应用并同步 frpc 路由。
pub async fn set_enabled(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<EnabledPayload>, JsonRejection>,
) -> Result<Json<core::NginxStatus>, ApiError> {
    let payload = parse_payload(payload)?;
    let previous = Settings::load(&state.db, &state.config)
        .await?
        .nginx_enabled;
    settings::set_value(
        &state.db,
        settings::KEY_NGINX_ENABLED,
        &payload.enabled.to_string(),
    )
    .await?;
    if let Err(err) = state.nginx.apply().await {
        // 开启失败时回滚开关，避免 frpc 把域名指向一个没启动的 nginx
        let _ = settings::set_value(
            &state.db,
            settings::KEY_NGINX_ENABLED,
            &previous.to_string(),
        )
        .await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(err));
    }
    // 启用 / 停用 nginx 会改变受管域名的 frpc 后端指向，需要重新应用 frpc
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "{}内置 nginx",
            if payload.enabled { "启用" } else { "停用" }
        ),
        &format!(
            "{} built-in nginx",
            if payload.enabled {
                "Enabled"
            } else {
                "Disabled"
            }
        ),
    )
    .await;
    Ok(Json(state.nginx.status()))
}

/// `PUT /api/nginx/http-port`：修改 nginx HTTP 监听端口（只绑定 127.0.0.1）。
pub async fn set_http_port(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<HttpPortPayload>, JsonRejection>,
) -> Result<Json<core::NginxStatus>, ApiError> {
    let payload = parse_payload(payload)?;
    let port =
        settings::validate_nginx_http_port(payload.http_port).map_err(ApiError::BadRequest)?;
    ensure_port_not_reserved(&state, port, "nginx HTTP 端口").await?;
    let streams = core::list_streams(&state.db).await?;
    if let Some(conflict) = streams
        .iter()
        .find(|stream| stream.enabled != 0 && stream.listen_port == i64::from(port))
    {
        let label = if conflict.name.is_empty() {
            format!("TCP 代理 #{}", conflict.id)
        } else {
            format!("TCP 代理「{}」", conflict.name)
        };
        return Err(ApiError::BadRequest(format!(
            "HTTP 端口 {port} 已被{label}占用，请先调整或停用该 TCP 代理"
        )));
    }
    let previous = Settings::load(&state.db, &state.config)
        .await?
        .nginx_http_port;
    settings::set_value(&state.db, settings::KEY_NGINX_HTTP_PORT, &port.to_string()).await?;
    if let Err(err) = state.nginx.apply().await {
        let _ = settings::set_value(
            &state.db,
            settings::KEY_NGINX_HTTP_PORT,
            &previous.to_string(),
        )
        .await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(err));
    }
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("Nginx HTTP 监听端口改为 {port}"),
        &format!("Nginx HTTP listen port changed to {port}"),
    )
    .await;
    Ok(Json(state.nginx.status()))
}

/// `POST /api/nginx/apply`：重新生成配置并应用（失败回滚）。
pub async fn apply(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<core::NginxStatus>, ApiError> {
    state.nginx.apply().await.map_err(ApiError::BadRequest)?;
    state.trigger_apply();
    Ok(Json(state.nginx.status()))
}

/// `POST /api/nginx/restart`：只重启 nginx 进程。
pub async fn restart(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<core::NginxStatus>, ApiError> {
    state.nginx.restart().await.map_err(ApiError::BadRequest)?;
    Ok(Json(state.nginx.status()))
}

/// `GET /api/nginx/config`：按当前数据库配置生成的 nginx.conf 预览。
pub async fn config(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<core::NginxConfigView>, ApiError> {
    core::config_view(&state.config, &state.db)
        .await
        .map(Json)
        .map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))
}

/// `GET /api/nginx/logs?kind=error|access|stream&lines=100`
pub async fn logs(
    State(state): State<AppState>,
    _authed: Authed,
    Query(query): Query<LogQuery>,
) -> Result<Json<core::NginxLogView>, ApiError> {
    let kind = query.kind.unwrap_or_else(|| "error".to_string());
    let lines = query.lines.unwrap_or(100);
    core::read_log_tail(&state.config, &kind, lines)
        .map(Json)
        .map_err(ApiError::BadRequest)
}

// ── HTTP 站点 CRUD ───────────────────────────────────────────────────

/// `GET /api/nginx/sites`
pub async fn list_sites(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Vec<core::NginxSiteView>>, ApiError> {
    let sites = core::list_sites(&state.db).await?;
    Ok(Json(sites.iter().map(core::NginxSiteView::from).collect()))
}

/// `POST /api/nginx/sites`
pub async fn create_site(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<SitePayload>, JsonRejection>,
) -> Result<Json<core::NginxSiteView>, ApiError> {
    let payload = parse_payload(payload)?;
    let (domain, routes) =
        core::validate_site(&payload.domain, &payload.routes).map_err(ApiError::BadRequest)?;
    ensure_domain_exists(&state, &domain).await?;
    let sites = core::list_sites(&state.db).await?;
    if core::find_site_domain_conflict(&sites, &domain, None).is_some() {
        return Err(ApiError::Conflict(format!(
            "域名 {domain} 已有 Nginx 站点，请直接编辑现有站点"
        )));
    }
    let row = match core::insert_site(&state.db, &domain, payload.enabled, &routes).await {
        Ok(row) => row,
        Err(err) if core::is_unique_violation(&err) => {
            return Err(ApiError::Conflict(format!(
                "域名 {domain} 已有 Nginx 站点，请直接编辑现有站点"
            )));
        }
        Err(err) => return Err(err.into()),
    };
    if let Err(err) = state.nginx.apply().await {
        let _ = core::delete_site(&state.db, row.id).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（站点未保存）：{err}"
        )));
    }
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "保存 Nginx 站点 {domain}（{} 条路径{}）",
            routes.len(),
            if payload.enabled { "" } else { "，已停用" }
        ),
        &format!(
            "Saved Nginx site {domain} ({} route(s){})",
            routes.len(),
            if payload.enabled { "" } else { ", disabled" }
        ),
    )
    .await;
    Ok(Json(core::NginxSiteView::from(&row)))
}

/// `PUT /api/nginx/sites/{id}`
pub async fn update_site(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<SitePayload>, JsonRejection>,
) -> Result<Json<core::NginxSiteView>, ApiError> {
    let payload = parse_payload(payload)?;
    let Some(existing) = core::get_site(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let (domain, routes) =
        core::validate_site(&payload.domain, &payload.routes).map_err(ApiError::BadRequest)?;
    ensure_domain_exists(&state, &domain).await?;
    let sites = core::list_sites(&state.db).await?;
    if let Some(other) = core::find_site_domain_conflict(&sites, &domain, Some(id)) {
        return Err(ApiError::Conflict(format!(
            "域名 {domain} 已被另一个 Nginx 站点（#{other}）使用"
        )));
    }
    let row = match core::update_site(&state.db, id, &domain, payload.enabled, &routes).await {
        Ok(Some(row)) => row,
        Ok(None) => return Err(ApiError::NotFound),
        Err(err) if core::is_unique_violation(&err) => {
            return Err(ApiError::Conflict(format!(
                "域名 {domain} 已被另一个 Nginx 站点使用"
            )));
        }
        Err(err) => return Err(err.into()),
    };
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_site(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（修改未保存）：{err}"
        )));
    }
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("修改 Nginx 站点 {domain}（{} 条路径）", routes.len()),
        &format!("Updated Nginx site {domain} ({} route(s))", routes.len()),
    )
    .await;
    Ok(Json(core::NginxSiteView::from(&row)))
}

/// `PUT /api/nginx/sites/{id}/enabled`
pub async fn toggle_site(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<EnabledPayload>, JsonRejection>,
) -> Result<Json<core::NginxSiteView>, ApiError> {
    let payload = parse_payload(payload)?;
    let Some(existing) = core::get_site(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let Some(row) = core::set_site_enabled(&state.db, id, payload.enabled).await? else {
        return Err(ApiError::NotFound);
    };
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_site(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（启用状态未保存）：{err}"
        )));
    }
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "{} Nginx 站点 {}",
            if payload.enabled { "启用" } else { "停用" },
            row.domain
        ),
        &format!(
            "{} Nginx site {}",
            if payload.enabled {
                "Enabled"
            } else {
                "Disabled"
            },
            row.domain
        ),
    )
    .await;
    Ok(Json(core::NginxSiteView::from(&row)))
}

/// `DELETE /api/nginx/sites/{id}`
pub async fn delete_site(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    let Some(existing) = core::get_site(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    if !core::delete_site(&state.db, id).await? {
        return Err(ApiError::NotFound);
    }
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_site(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（站点未删除）：{err}"
        )));
    }
    state.trigger_apply();
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("删除 Nginx 站点 {}", existing.domain),
        &format!("Deleted Nginx site {}", existing.domain),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

// ── TCP 端口代理 CRUD ─────────────────────────────────────────────────

/// `GET /api/nginx/streams`
pub async fn list_streams(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Vec<core::NginxStreamView>>, ApiError> {
    let streams = core::list_streams(&state.db).await?;
    Ok(Json(
        streams.iter().map(core::NginxStreamView::from).collect(),
    ))
}

async fn check_stream_rules(
    state: &AppState,
    validated: &ValidatedStream,
    self_id: Option<i64>,
    enabled: bool,
) -> Result<(), ApiError> {
    if !enabled {
        return Ok(());
    }
    ensure_port_not_reserved(state, validated.listen_port, "TCP 监听端口").await?;
    let settings = Settings::load(&state.db, &state.config).await?;
    let streams = core::list_streams(&state.db).await?;
    core::check_stream_conflicts(&streams, validated, self_id, settings.nginx_http_port)
        .map_err(ApiError::BadRequest)
}

/// `POST /api/nginx/streams`
pub async fn create_stream(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<StreamPayload>, JsonRejection>,
) -> Result<Json<core::NginxStreamView>, ApiError> {
    let payload = parse_payload(payload)?;
    let validated = core::validate_stream(
        &payload.name,
        &payload.listen_addr,
        payload.listen_port,
        &payload.upstream,
    )
    .map_err(ApiError::BadRequest)?;
    check_stream_rules(&state, &validated, None, payload.enabled).await?;
    let row = core::insert_stream(
        &state.db,
        &validated.name,
        payload.enabled,
        &validated.listen_addr,
        validated.listen_port,
        &validated.upstream,
    )
    .await?;
    if let Err(err) = state.nginx.apply().await {
        let _ = core::delete_stream(&state.db, row.id).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（TCP 代理未保存）：{err}"
        )));
    }
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "保存 Nginx TCP 代理：{}:{} → {}{}",
            validated.listen_addr,
            validated.listen_port,
            validated.upstream,
            if payload.enabled {
                ""
            } else {
                "（已停用）"
            }
        ),
        &format!(
            "Saved Nginx TCP proxy: {}:{} → {}{}",
            validated.listen_addr,
            validated.listen_port,
            validated.upstream,
            if payload.enabled { "" } else { " (disabled)" }
        ),
    )
    .await;
    Ok(Json(core::NginxStreamView::from(&row)))
}

/// `PUT /api/nginx/streams/{id}`
pub async fn update_stream(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<StreamPayload>, JsonRejection>,
) -> Result<Json<core::NginxStreamView>, ApiError> {
    let payload = parse_payload(payload)?;
    let Some(existing) = core::get_stream(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let validated = core::validate_stream(
        &payload.name,
        &payload.listen_addr,
        payload.listen_port,
        &payload.upstream,
    )
    .map_err(ApiError::BadRequest)?;
    check_stream_rules(&state, &validated, Some(id), payload.enabled).await?;
    let Some(row) = core::update_stream(
        &state.db,
        id,
        &validated.name,
        payload.enabled,
        &validated.listen_addr,
        validated.listen_port,
        &validated.upstream,
    )
    .await?
    else {
        return Err(ApiError::NotFound);
    };
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_stream(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（修改未保存）：{err}"
        )));
    }
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "修改 Nginx TCP 代理：{}:{} → {}",
            validated.listen_addr, validated.listen_port, validated.upstream
        ),
        &format!(
            "Updated Nginx TCP proxy: {}:{} → {}",
            validated.listen_addr, validated.listen_port, validated.upstream
        ),
    )
    .await;
    Ok(Json(core::NginxStreamView::from(&row)))
}

/// `PUT /api/nginx/streams/{id}/enabled`
pub async fn toggle_stream(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<EnabledPayload>, JsonRejection>,
) -> Result<Json<core::NginxStreamView>, ApiError> {
    let payload = parse_payload(payload)?;
    let Some(existing) = core::get_stream(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    if payload.enabled {
        let validated = core::validate_stream(
            &existing.name,
            &existing.listen_addr,
            u16::try_from(existing.listen_port).unwrap_or(0),
            &existing.upstream,
        )
        .map_err(ApiError::BadRequest)?;
        check_stream_rules(&state, &validated, Some(id), true).await?;
    }
    let Some(row) = core::set_stream_enabled(&state.db, id, payload.enabled).await? else {
        return Err(ApiError::NotFound);
    };
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_stream(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（启用状态未保存）：{err}"
        )));
    }
    let label = if row.name.is_empty() {
        format!("{}:{}", row.listen_addr, row.listen_port)
    } else {
        row.name.clone()
    };
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "{} Nginx TCP 代理 {label}",
            if payload.enabled { "启用" } else { "停用" }
        ),
        &format!(
            "{} Nginx TCP proxy {label}",
            if payload.enabled {
                "Enabled"
            } else {
                "Disabled"
            }
        ),
    )
    .await;
    Ok(Json(core::NginxStreamView::from(&row)))
}

/// `DELETE /api/nginx/streams/{id}`
pub async fn delete_stream(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    let Some(existing) = core::get_stream(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    if !core::delete_stream(&state.db, id).await? {
        return Err(ApiError::NotFound);
    }
    if let Err(err) = state.nginx.apply().await {
        let _ = core::restore_stream(&state.db, &existing).await;
        let _ = state.nginx.apply().await;
        return Err(ApiError::BadRequest(format!(
            "应用 nginx 配置失败（TCP 代理未删除）：{err}"
        )));
    }
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "删除 Nginx TCP 代理：{}:{} → {}",
            existing.listen_addr, existing.listen_port, existing.upstream
        ),
        &format!(
            "Deleted Nginx TCP proxy: {}:{} → {}",
            existing.listen_addr, existing.listen_port, existing.upstream
        ),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

// ── nginx 托管版本管理 ───────────────────────────────────────────────

async fn load_version_view(
    state: &AppState,
) -> Result<crate::nginx_versions::NginxVersionsView, ApiError> {
    crate::nginx_versions::versions_view(&state.config, &state.db)
        .await
        .map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))
}

/// `GET /api/nginx/versions`：已安装的托管版本、当前选中项与系统 nginx 信息。
pub async fn versions(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<crate::nginx_versions::NginxVersionsView>, ApiError> {
    Ok(Json(load_version_view(&state).await?))
}

/// `GET /api/nginx/versions/available`：按下载源顺序实时拉取 nginx.org 包目录；失败回退内置常用版本。
pub async fn available_versions(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<crate::nginx_versions::AvailableNginxVersions>, ApiError> {
    let settings = Settings::load(&state.db, &state.config).await?;
    let bases = if settings.nginx_download_bases.is_empty() {
        vec![crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string()]
    } else {
        settings.nginx_download_bases
    };
    Ok(Json(
        crate::nginx_versions::available_versions_view_sources(&bases).await,
    ))
}

#[derive(Debug, Deserialize)]
pub struct NginxDownloadPayload {
    pub version: String,
}

/// `POST /api/nginx/versions/download`：从下载源拉取官方 .deb → 解包 → `-v` 核对 → 安装到托管目录。
pub async fn download_version(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<NginxDownloadPayload>, JsonRejection>,
) -> Result<Json<crate::nginx_versions::NginxVersionsView>, ApiError> {
    let payload = parse_payload(payload)?;
    let version =
        crate::nginx_versions::normalize_version(&payload.version).map_err(ApiError::BadRequest)?;
    let settings = Settings::load(&state.db, &state.config).await?;
    let bases = if settings.nginx_download_bases.is_empty() {
        vec![crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string()]
    } else {
        settings.nginx_download_bases
    };
    crate::nginx_versions::download_and_install_from_sources(
        &state.config.data_dir,
        &version,
        &bases,
    )
    .await
    .map_err(ApiError::BadRequest)?;
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("已下载并安装 nginx {version}"),
        &format!("Downloaded and installed nginx {version}"),
    )
    .await;
    Ok(Json(load_version_view(&state).await?))
}

/// `DELETE /api/nginx/versions/{version}`：删除未在使用的托管版本。
pub async fn delete_version(
    State(state): State<AppState>,
    _authed: Authed,
    Path(version): Path<String>,
) -> Result<Json<crate::nginx_versions::NginxVersionsView>, ApiError> {
    let version =
        crate::nginx_versions::normalize_version(&version).map_err(ApiError::BadRequest)?;
    let selected = settings::get_value(&state.db, settings::KEY_NGINX_VERSION)
        .await?
        .unwrap_or_default();
    if selected.trim() == version {
        return Err(ApiError::BadRequest(format!(
            "nginx {version} 正在使用中，请先切换到其他版本再删除"
        )));
    }
    let data_dir = state.config.data_dir.clone();
    let target = version.clone();
    tokio::task::spawn_blocking(move || crate::nginx_versions::remove_version(&data_dir, &target))
        .await
        .map_err(|err| ApiError::Internal(anyhow::anyhow!("删除 nginx 版本任务失败：{err}")))?
        .map_err(ApiError::BadRequest)?;
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("已删除 nginx 版本 {version}"),
        &format!("Deleted nginx version {version}"),
    )
    .await;
    Ok(Json(load_version_view(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct NginxVersionPayload {
    /// 托管版本号（如 `1.30.9`）；空字符串表示切回系统自带 nginx。
    pub version: String,
}

/// `PUT /api/nginx/version`：切换当前使用的 nginx（系统自带 ↔ 已安装的托管版本）。
/// 启用状态下会停止旧进程并用新二进制重新应用，失败自动回滚到原版本。
pub async fn set_version(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<NginxVersionPayload>, JsonRejection>,
) -> Result<Json<crate::nginx_versions::NginxVersionsView>, ApiError> {
    let payload = parse_payload(payload)?;
    let raw = payload.version.trim();
    let version = if raw.is_empty() {
        String::new()
    } else {
        crate::nginx_versions::normalize_version(raw).map_err(ApiError::BadRequest)?
    };
    let previous = settings::get_value(&state.db, settings::KEY_NGINX_VERSION)
        .await?
        .unwrap_or_default();
    let previous = crate::nginx_versions::normalize_version(&previous).unwrap_or_default();
    if version == previous {
        return Ok(Json(load_version_view(&state).await?));
    }
    if !version.is_empty() {
        let bin = crate::nginx_versions::managed_bin(&state.config.data_dir, &version);
        if !bin.is_file() {
            return Err(ApiError::BadRequest(format!(
                "nginx {version} 尚未安装，请先下载"
            )));
        }
    }
    settings::set_value(&state.db, settings::KEY_NGINX_VERSION, &version).await?;
    let target = crate::nginx_versions::resolve_bin(&state.config, &version);
    if let Err(err) = state.nginx.set_bin(target).await {
        // 回滚设置并恢复原来的可执行文件
        let _ = settings::set_value(&state.db, settings::KEY_NGINX_VERSION, &previous).await;
        let old_bin = crate::nginx_versions::resolve_bin(&state.config, &previous);
        let _ = state.nginx.set_bin(old_bin).await;
        return Err(ApiError::BadRequest(format!(
            "切换 nginx 版本失败（已回滚到原版本）：{err}"
        )));
    }
    let label = |v: &str| {
        if v.is_empty() {
            "系统 nginx".to_string()
        } else {
            format!("托管版本 {v}")
        }
    };
    let label_en = |v: &str| {
        if v.is_empty() {
            "System nginx".to_string()
        } else {
            format!("Managed {v}")
        }
    };
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "切换 nginx 版本：{} → {}",
            label(&previous),
            label(&version)
        ),
        &format!(
            "Switched nginx version: {} → {}",
            label_en(&previous),
            label_en(&version)
        ),
    )
    .await;
    Ok(Json(load_version_view(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct NginxDownloadBasesPayload {
    pub bases: Vec<String>,
}

/// `PUT /api/nginx/download-bases`：保存 nginx 下载源列表（nginx.org 官方包目录），保存为默认源表示恢复默认。
pub async fn set_download_bases(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<NginxDownloadBasesPayload>, JsonRejection>,
) -> Result<Json<crate::nginx_versions::NginxVersionsView>, ApiError> {
    let payload = parse_payload(payload)?;
    let mut bases = settings::validate_source_list("nginx 下载源", &payload.bases)
        .map_err(ApiError::BadRequest)?;
    if bases.is_empty() {
        bases = vec![crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string()];
    }
    let current = Settings::load(&state.db, &state.config).await?;
    if bases != current.nginx_download_bases {
        settings::set_value(
            &state.db,
            settings::KEY_NGINX_DOWNLOAD_BASES,
            &serde_json::to_string(&bases).unwrap_or_else(|_| "[]".to_string()),
        )
        .await?;
        db::log_event(
            &state.db,
            None,
            "info",
            &format!("更新 nginx 下载源（{} 个）", bases.len()),
            &format!("Updated nginx download sources ({})", bases.len()),
        )
        .await;
    }
    Ok(Json(load_version_view(&state).await?))
}

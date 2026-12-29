//! frpc 控制接口：状态、应用配置、重启进程、配置查看/反向解析、版本管理（列表 / 下载安装 / 删除）。

use std::collections::HashSet;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};

use super::{ApiError, AppState, Authed};
use crate::config::Config;
use crate::custom_proxies::{self, CustomProxyView, ParsedProxyBlock};
use crate::db;
use crate::domains;
use crate::frpc::{self, FrpcStatus};
use crate::frpc_config;
use crate::frpc_versions::{self, AvailableVersions, VersionsView};
use crate::settings::{self, Settings, SettingsView};

/// `GET /api/frpc/status`
pub async fn status(State(state): State<AppState>, _authed: Authed) -> Json<FrpcStatus> {
    Json(state.frpc.status())
}

/// `POST /api/frpc/apply`：重新渲染配置 → verify → 替换 → 重启 → 失败回滚。
pub async fn apply(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<FrpcStatus>, ApiError> {
    state.frpc.apply().await.map_err(ApiError::BadRequest)?;
    Ok(Json(state.frpc.status()))
}

/// `POST /api/frpc/restart`：只重启 frpc 进程。
pub async fn restart(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<FrpcStatus>, ApiError> {
    state.frpc.restart().await.map_err(ApiError::BadRequest)?;
    Ok(Json(state.frpc.status()))
}

/// `GET /api/frpc/config`：当前 frpc.toml（token 脱敏）或按设置与域名渲染的预览。
pub async fn config(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<frpc::FrpcConfigView>, ApiError> {
    frpc::config_view(&state.config, &state.db)
        .await
        .map(Json)
        .map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))
}

#[derive(Debug, Deserialize)]
pub struct ConfigUpdatePayload {
    /// 编辑后的 frpc.toml 文本。
    pub content: String,
    /// 解析保存后是否触发应用并重启 frpc（默认 true）。
    #[serde(default = "default_apply")]
    pub apply: bool,
}

fn default_apply() -> bool {
    true
}

#[derive(Debug, Serialize)]
pub struct CustomProxySyncSummary {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    /// 同步完成后的自定义代理总数（含停用的）。
    pub total: usize,
    /// 配置里出现、但处于停用状态的自定义代理名（只更新了内容，未自动启用）。
    pub disabled_present: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ParsedSummary {
    /// 有变动的 settings 键（不包含任何值，特别是 token 只以键名出现）。
    pub changed: Vec<String>,
    pub warnings: Vec<String>,
    /// 按「域名管理」重新生成后的受管代理数量（不含自定义代理）。
    pub proxy_count: usize,
    pub token_updated: bool,
    /// 从 `[[proxies]]` 同步自定义代理的结果。
    pub custom_proxies: CustomProxySyncSummary,
}

#[derive(Debug, Serialize)]
pub struct ConfigUpdateResponse {
    pub applied: bool,
    pub parsed: ParsedSummary,
    pub settings: SettingsView,
    pub proxies: Vec<CustomProxyView>,
}

/// `PUT /api/frpc/config`：把编辑后的 frpc.toml 解析回界面设置与自定义代理；可同时触发应用并重启 frpc。
pub async fn update_config(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<ConfigUpdatePayload>, JsonRejection>,
) -> Result<Json<ConfigUpdateResponse>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let current = Settings::load(&state.db, &state.config).await?;
    let parsed = frpc_config::parse_config_text(&payload.content).map_err(ApiError::BadRequest)?;
    let (next, changed, token_updated) = parsed.apply_to(&current);
    let rows = domains::list(&state.db).await?;
    let domain_proxy_names = custom_proxies::managed_proxy_names(&rows);
    let nginx_sites = crate::nginx::list_sites(&state.db).await?;
    let nginx_routes = crate::nginx::frpc_route_ports(&next, &nginx_sites);
    let expected = frpc_config::expected_managed_proxies_with_nginx(
        &next,
        &rows,
        &nginx_routes,
        &state.config.data_dir,
    );
    let mut warnings = parsed.warnings.clone();
    if let Some(warning) = parsed.managed_proxy_warning(&expected, &domain_proxy_names) {
        warnings.push(warning);
    }

    // 非受管 `[[proxies]]` → 同步为自定义代理。先校验冲突，再落库。
    let custom_blocks = parsed.custom_proxy_blocks(&domain_proxy_names);
    let existing_proxies = custom_proxies::list(&state.db).await?;
    let plan = custom_proxies::plan_sync(&existing_proxies, &custom_blocks)
        .map_err(ApiError::BadRequest)?;
    let managed_domains = custom_proxies::managed_domain_names(&rows);
    let enabled_refs: Vec<&ParsedProxyBlock> = plan.enabled_after.iter().collect();
    custom_proxies::check_conflicts(&enabled_refs, &managed_domains, &domain_proxy_names)
        .map_err(ApiError::BadRequest)?;
    for name in &plan.disabled_present {
        warnings.push(format!(
            "自定义代理「{name}」当前已停用：本次只更新了内容，不会自动启用（可在自定义代理列表里开启）"
        ));
    }

    let changed: Vec<String> = changed.into_iter().map(str::to_string).collect();
    let proxies_changed = plan.changed();
    if !changed.is_empty() {
        next.save(&state.db).await?;
    }
    if proxies_changed {
        custom_proxies::apply_sync_plan(&state.db, &plan).await?;
    }
    if !changed.is_empty() || proxies_changed {
        let suffix = if payload.apply {
            ""
        } else {
            "（未应用，等待「保存并应用」）"
        };
        let suffix_en = if payload.apply {
            ""
        } else {
            " (not applied; waiting for Save & Apply)"
        };
        let counts = format!("+{} ~{} -{}", plan.added(), plan.updated(), plan.removed());
        let message = if changed.is_empty() {
            format!("从 frpc.toml 同步自定义代理{suffix}：{counts}")
        } else if proxies_changed {
            format!(
                "从 frpc.toml 解析并更新设置{suffix}：{}；同步自定义代理 {counts}",
                changed.join(", ")
            )
        } else {
            format!(
                "从 frpc.toml 解析并更新设置{suffix}：{}",
                changed.join(", ")
            )
        };
        let message_en = if changed.is_empty() {
            format!("Synced custom proxies from frpc.toml{suffix_en}: {counts}")
        } else if proxies_changed {
            format!(
                "Parsed frpc.toml and updated settings{suffix_en}: {}; synced custom proxies {counts}",
                changed.join(", ")
            )
        } else {
            format!(
                "Parsed frpc.toml and updated settings{suffix_en}: {}",
                changed.join(", ")
            )
        };
        db::log_event(&state.db, None, "info", &message, &message_en).await;
    }
    if payload.apply {
        state.trigger_apply();
    }
    let proxies = proxy_list(&state).await?;
    Ok(Json(ConfigUpdateResponse {
        applied: payload.apply,
        parsed: ParsedSummary {
            changed,
            warnings,
            proxy_count: expected.len(),
            token_updated,
            custom_proxies: CustomProxySyncSummary {
                added: plan.added(),
                updated: plan.updated(),
                removed: plan.removed(),
                total: plan.total_after,
                disabled_present: plan.disabled_present.clone(),
            },
        },
        settings: state.settings_view(&next),
        proxies,
    }))
}

// ── 自定义代理 CRUD ─────────────────────────────────────────────────

async fn proxy_list(state: &AppState) -> Result<Vec<CustomProxyView>, ApiError> {
    let rows = custom_proxies::list(&state.db).await?;
    Ok(custom_proxies::views(&rows))
}

/// 域名管理占用的域名（`managed_domains`）与代理名称（每行的有效名称）。
async fn managed_names(state: &AppState) -> Result<(HashSet<String>, HashSet<String>), ApiError> {
    let rows = domains::list(&state.db).await?;
    Ok((
        custom_proxies::managed_domain_names(&rows),
        custom_proxies::managed_proxy_names(&rows),
    ))
}

/// 现有启用中的自定义代理（可跳过正在编辑的那一条）。
async fn enabled_blocks(
    rows: &[custom_proxies::CustomProxy],
    skip_id: Option<i64>,
) -> Result<Vec<ParsedProxyBlock>, ApiError> {
    let mut blocks = Vec::new();
    for row in rows {
        if row.enabled == 0 || Some(row.id) == skip_id {
            continue;
        }
        let parsed = custom_proxies::parse_proxy_block(&row.content).map_err(|err| {
            ApiError::Internal(anyhow::anyhow!(
                "自定义代理「{}」的已存配置无法解析：{err}",
                row.name
            ))
        })?;
        blocks.push(parsed);
    }
    Ok(blocks)
}

/// `GET /api/frpc/proxies`：自定义代理列表。
pub async fn list_proxies(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Vec<CustomProxyView>>, ApiError> {
    Ok(Json(proxy_list(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct ProxyCreatePayload {
    pub content: String,
    #[serde(default = "default_proxy_enabled")]
    pub enabled: bool,
    #[serde(default = "default_apply")]
    pub apply: bool,
}

fn default_proxy_enabled() -> bool {
    true
}

/// `POST /api/frpc/proxies`：新增自定义代理（校验 + 冲突检查后保存，默认触发应用）。
pub async fn create_proxy(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<ProxyCreatePayload>, JsonRejection>,
) -> Result<Json<Vec<CustomProxyView>>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let parsed =
        custom_proxies::parse_proxy_block(&payload.content).map_err(ApiError::BadRequest)?;
    let rows = custom_proxies::list(&state.db).await?;
    if rows.iter().any(|row| row.name == parsed.name) {
        return Err(ApiError::Conflict(format!(
            "自定义代理「{}」已存在",
            parsed.name
        )));
    }
    let mut blocks = enabled_blocks(&rows, None).await?;
    if payload.enabled {
        blocks.push(parsed.clone());
    }
    let refs: Vec<&ParsedProxyBlock> = blocks.iter().collect();
    let (managed, domain_proxy_names) = managed_names(&state).await?;
    custom_proxies::check_conflicts(&refs, &managed, &domain_proxy_names)
        .map_err(ApiError::BadRequest)?;
    custom_proxies::insert(&state.db, &parsed, payload.enabled).await?;
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("新增自定义代理「{}」（{}）", parsed.name, parsed.proxy_type),
        &format!(
            "Added custom proxy \"{}\" ({})",
            parsed.name, parsed.proxy_type
        ),
    )
    .await;
    if payload.apply {
        state.trigger_apply();
    }
    Ok(Json(proxy_list(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct ProxyUpdatePayload {
    /// 新的代理块；缺省表示不改内容（如仅切换启用状态）。
    pub content: Option<String>,
    /// 新的启用状态；缺省表示保持原状态。
    pub enabled: Option<bool>,
    #[serde(default = "default_apply")]
    pub apply: bool,
}

/// `PUT /api/frpc/proxies/{id}`：编辑 / 启用 / 停用自定义代理。
pub async fn update_proxy(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<ProxyUpdatePayload>, JsonRejection>,
) -> Result<Json<Vec<CustomProxyView>>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let Some(existing) = custom_proxies::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let existing_parsed = custom_proxies::parse_proxy_block(&existing.content).map_err(|err| {
        ApiError::Internal(anyhow::anyhow!(
            "自定义代理「{}」的已存配置无法解析：{err}",
            existing.name
        ))
    })?;
    let new_enabled = payload.enabled.unwrap_or(existing.enabled != 0);
    let parsed = match &payload.content {
        Some(content) => {
            custom_proxies::parse_proxy_block(content).map_err(ApiError::BadRequest)?
        }
        None => existing_parsed.clone(),
    };
    let content_changed = match &payload.content {
        Some(_) => parsed.block != existing.content.trim(),
        None => false,
    };
    let enabled_changed = new_enabled != (existing.enabled != 0);
    if !content_changed && !enabled_changed {
        return Ok(Json(proxy_list(&state).await?));
    }
    let rows = custom_proxies::list(&state.db).await?;
    if rows
        .iter()
        .any(|row| row.id != id && row.name == parsed.name)
    {
        return Err(ApiError::Conflict(format!(
            "自定义代理「{}」已存在",
            parsed.name
        )));
    }
    let mut blocks = enabled_blocks(&rows, Some(id)).await?;
    if new_enabled {
        blocks.push(parsed.clone());
    }
    let refs: Vec<&ParsedProxyBlock> = blocks.iter().collect();
    let (managed, domain_proxy_names) = managed_names(&state).await?;
    custom_proxies::check_conflicts(&refs, &managed, &domain_proxy_names)
        .map_err(ApiError::BadRequest)?;
    custom_proxies::update(&state.db, id, &parsed, new_enabled).await?;

    let mut notes: Vec<String> = Vec::new();
    let mut notes_en: Vec<String> = Vec::new();
    if existing.name != parsed.name {
        notes.push(format!("重命名为「{}」", parsed.name));
        notes_en.push(format!("renamed to \"{}\"", parsed.name));
    }
    if content_changed {
        notes.push("更新配置".to_string());
        notes_en.push("config updated".to_string());
    }
    if enabled_changed {
        notes.push(if new_enabled { "启用" } else { "停用" }.to_string());
        notes_en.push(if new_enabled { "enabled" } else { "disabled" }.to_string());
    }
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("修改自定义代理「{}」：{}", parsed.name, notes.join("、")),
        &format!(
            "Updated custom proxy \"{}\": {}",
            parsed.name,
            notes_en.join(", ")
        ),
    )
    .await;
    if payload.apply {
        state.trigger_apply();
    }
    Ok(Json(proxy_list(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct ProxyDeleteQuery {
    #[serde(default = "default_apply")]
    pub apply: bool,
}

/// `DELETE /api/frpc/proxies/{id}`：删除自定义代理（默认触发应用）。
pub async fn delete_proxy(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    Query(query): Query<ProxyDeleteQuery>,
) -> Result<Json<Vec<CustomProxyView>>, ApiError> {
    let Some(existing) = custom_proxies::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    custom_proxies::delete(&state.db, id).await?;
    let proxy_type = custom_proxies::parse_proxy_block(&existing.content)
        .map(|parsed| parsed.proxy_type)
        .unwrap_or_else(|_| "unknown".into());
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("删除自定义代理「{}」（{proxy_type}）", existing.name),
        &format!("Deleted custom proxy \"{}\" ({proxy_type})", existing.name),
    )
    .await;
    if query.apply {
        state.trigger_apply();
    }
    Ok(Json(proxy_list(&state).await?))
}

/// 生效的版本列表 API 顺序：显式自定义的 `frpc.releases_apis` 优先；否则从下载源推导
/// （GitHub releases 源 → `api.github.com/repos/{owner}/{repo}/releases`）；都没有时用 `frpc.releases_apis`。
pub fn effective_releases_apis(_config: &Config, settings: &Settings) -> Vec<String> {
    // 显式改过版本列表源（API 或旧版本界面）→ 尊重它
    let default_apis = vec![frpc_versions::DEFAULT_FRP_RELEASES_API.to_string()];
    if settings.frpc_releases_apis != default_apis {
        return settings.frpc_releases_apis.clone();
    }
    // 否则从下载源推导（GitHub 源 → api.github.com）；自建镜像前缀推导不出时回落 releases_apis
    let derived = frpc_versions::releases_apis_from_sources(&settings.frpc_download_bases);
    if derived.is_empty() {
        settings.frpc_releases_apis.clone()
    } else {
        derived
    }
}

/// `GET /api/frpc/versions/available`：按顺序请求版本列表源（失败回退内置常用版本）。
pub async fn available_versions(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<AvailableVersions>, ApiError> {
    let settings = Settings::load(&state.db, &state.config).await?;
    let apis = effective_releases_apis(&state.config, &settings);
    Ok(Json(
        frpc_versions::available_versions_view_sources(&apis).await,
    ))
}

async fn load_versions(state: &AppState) -> Result<VersionsView, ApiError> {
    frpc_versions::versions_view(&state.config, &state.db)
        .await
        .map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))
}

/// `GET /api/frpc/versions`：已安装的托管版本与当前选中项。
pub async fn versions(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<VersionsView>, ApiError> {
    Ok(Json(load_versions(&state).await?))
}

#[derive(Debug, Deserialize)]
pub struct DownloadPayload {
    pub version: String,
}

/// `POST /api/frpc/versions/download`：下载官方 release → SHA-256 校验 → `-v` 核对 → 安装。
pub async fn download(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<DownloadPayload>, JsonRejection>,
) -> Result<Json<VersionsView>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let version =
        frpc_versions::normalize_version(&payload.version).map_err(ApiError::BadRequest)?;
    let settings = Settings::load(&state.db, &state.config).await?;
    frpc_versions::download_and_install_from_sources(
        &state.config.data_dir,
        &version,
        &settings.frpc_download_bases,
    )
    .await
    .map_err(ApiError::BadRequest)?;
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("已下载并安装 frpc {version}"),
        &format!("Downloaded and installed frpc {version}"),
    )
    .await;
    Ok(Json(load_versions(&state).await?))
}

/// `DELETE /api/frpc/versions/{version}`：删除未在使用的托管版本。
pub async fn delete_version(
    State(state): State<AppState>,
    _authed: Authed,
    Path(version): Path<String>,
) -> Result<Json<VersionsView>, ApiError> {
    let version = frpc_versions::normalize_version(&version).map_err(ApiError::BadRequest)?;
    let selected = settings::get_value(&state.db, settings::KEY_FRPC_VERSION)
        .await?
        .unwrap_or_default();
    if selected == version {
        return Err(ApiError::BadRequest(format!(
            "frpc {version} 正在使用中，请先切换到其他版本再删除"
        )));
    }
    let data_dir = state.config.data_dir.clone();
    let target = version.clone();
    tokio::task::spawn_blocking(move || frpc_versions::remove_version(&data_dir, &target))
        .await
        .map_err(|err| ApiError::Internal(anyhow::anyhow!("删除 frpc 版本任务失败：{err}")))?
        .map_err(ApiError::BadRequest)?;
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("已删除 frpc 版本 {version}"),
        &format!("Deleted frpc version {version}"),
    )
    .await;
    Ok(Json(load_versions(&state).await?))
}

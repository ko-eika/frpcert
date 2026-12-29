//! 证书同步目标接口：按域名管理部署目标（阿里云 CDN/SLB、腾讯云 CDN/CLB）并手动触发同步。

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Authed};
use crate::db;
use crate::deploy::{
    self, DeployTargetRow, DeployTargetView, ValidatedTarget, config_summary, kind_label,
    kind_label_en,
};

#[derive(Debug, Deserialize)]
pub struct TargetPayload {
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub config: Value,
    /// 保存后是否立即同步（默认 true；目标停用时不同步）。
    #[serde(default)]
    pub sync: Option<bool>,
}

fn default_true() -> bool {
    true
}

fn parse_payload(
    payload: Result<Json<TargetPayload>, JsonRejection>,
) -> Result<TargetPayload, ApiError> {
    match payload {
        Ok(Json(payload)) => Ok(payload),
        Err(rejection) => Err(ApiError::BadRequest(format!(
            "请求体不合法：{}",
            rejection.body_text()
        ))),
    }
}

async fn ensure_domain(
    state: &AppState,
    domain_id: i64,
) -> Result<crate::domains::DomainRow, ApiError> {
    crate::domains::get(&state.db, domain_id)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn ensure_not_duplicate(
    state: &AppState,
    domain_id: i64,
    input: &ValidatedTarget,
    self_id: Option<i64>,
) -> Result<(), ApiError> {
    let existing = deploy::list_for_domain(&state.db, domain_id).await?;
    for row in existing {
        if Some(row.id) == self_id {
            continue;
        }
        let same_config = serde_json::from_str::<Value>(&row.config)
            .map(|value| value == input.config)
            .unwrap_or(false);
        if row.kind == input.kind && same_config {
            return Err(ApiError::Conflict(format!(
                "相同的同步目标已存在（{} / {}）",
                kind_label(&row.kind),
                config_summary(&row.kind, &input.config)
            )));
        }
    }
    Ok(())
}

fn describe(row: &DeployTargetRow) -> String {
    let config: Value = serde_json::from_str(&row.config).unwrap_or(Value::Null);
    let mut text = format!(
        "{}（{}）",
        kind_label(&row.kind),
        config_summary(&row.kind, &config)
    );
    if !row.name.is_empty() {
        text.push_str(&format!(" · {}", row.name));
    }
    text
}

/// 事件日志英文文案用的目标描述（结构与 `describe` 对应）。
fn describe_en(row: &DeployTargetRow) -> String {
    let config: Value = serde_json::from_str(&row.config).unwrap_or(Value::Null);
    let mut text = format!(
        "{} ({})",
        kind_label_en(&row.kind),
        config_summary(&row.kind, &config)
    );
    if !row.name.is_empty() {
        text.push_str(&format!(" · {}", row.name));
    }
    text
}

/// `GET /api/domains/{id}/targets`
pub async fn list(
    State(state): State<AppState>,
    Path(domain_id): Path<i64>,
    _authed: Authed,
) -> Result<Json<Vec<DeployTargetView>>, ApiError> {
    ensure_domain(&state, domain_id).await?;
    let rows = deploy::list_for_domain(&state.db, domain_id).await?;
    Ok(Json(rows.iter().map(DeployTargetRow::view).collect()))
}

/// `POST /api/domains/{id}/targets`
pub async fn create(
    State(state): State<AppState>,
    Path(domain_id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<TargetPayload>, JsonRejection>,
) -> Result<Response, ApiError> {
    let domain = ensure_domain(&state, domain_id).await?;
    let payload = parse_payload(payload)?;
    let input = deploy::validate_target(
        &payload.kind,
        &payload.name,
        payload.enabled,
        &payload.config,
    )
    .map_err(ApiError::BadRequest)?;
    ensure_not_duplicate(&state, domain_id, &input, None).await?;
    let row = deploy::insert(&state.db, domain_id, &input).await?;
    db::log_event(
        &state.db,
        Some(domain_id),
        "info",
        &format!(
            "新增证书同步目标：{}（域名 {}）",
            describe(&row),
            domain.domain
        ),
        &format!(
            "Added certificate sync target: {} (domain {})",
            describe_en(&row),
            domain.domain
        ),
    )
    .await;
    if row.enabled != 0 && payload.sync.unwrap_or(true) {
        state.deploy.spawn_sync_domain(domain_id);
    }
    Ok((StatusCode::CREATED, Json(row.view())).into_response())
}

/// `PUT /api/domains/{id}/targets/{target_id}`
pub async fn update(
    State(state): State<AppState>,
    Path((domain_id, target_id)): Path<(i64, i64)>,
    _authed: Authed,
    payload: Result<Json<TargetPayload>, JsonRejection>,
) -> Result<Json<DeployTargetView>, ApiError> {
    let domain = ensure_domain(&state, domain_id).await?;
    if deploy::get(&state.db, domain_id, target_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    let payload = parse_payload(payload)?;
    let input = deploy::validate_target(
        &payload.kind,
        &payload.name,
        payload.enabled,
        &payload.config,
    )
    .map_err(ApiError::BadRequest)?;
    ensure_not_duplicate(&state, domain_id, &input, Some(target_id)).await?;
    let row = deploy::update(&state.db, domain_id, target_id, &input)
        .await?
        .ok_or(ApiError::NotFound)?;
    db::log_event(
        &state.db,
        Some(domain_id),
        "info",
        &format!(
            "修改证书同步目标：{}（域名 {}）",
            describe(&row),
            domain.domain
        ),
        &format!(
            "Updated certificate sync target: {} (domain {})",
            describe_en(&row),
            domain.domain
        ),
    )
    .await;
    if row.enabled != 0 && payload.sync.unwrap_or(true) {
        state.deploy.spawn_sync_domain(domain_id);
    }
    Ok(Json(row.view()))
}

/// `DELETE /api/domains/{id}/targets/{target_id}`
pub async fn delete(
    State(state): State<AppState>,
    Path((domain_id, target_id)): Path<(i64, i64)>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    let domain = ensure_domain(&state, domain_id).await?;
    let Some(existing) = deploy::get(&state.db, domain_id, target_id).await? else {
        return Err(ApiError::NotFound);
    };
    deploy::delete(&state.db, domain_id, target_id).await?;
    db::log_event(
        &state.db,
        Some(domain_id),
        "info",
        &format!(
            "删除证书同步目标：{}（域名 {}）",
            describe(&existing),
            domain.domain
        ),
        &format!(
            "Deleted certificate sync target: {} (domain {})",
            describe_en(&existing),
            domain.domain
        ),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/domains/{id}/deploy`：立即把当前证书同步到该域名所有启用的同步目标。
pub async fn sync(
    State(state): State<AppState>,
    Path(domain_id): Path<i64>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    let _domain = ensure_domain(&state, domain_id).await?;
    let results = state.deploy.sync_domain(domain_id).await;
    let targets = deploy::list_for_domain(&state.db, domain_id).await?;
    Ok(Json(json!({
        "results": results,
        "targets": targets.iter().map(DeployTargetRow::view).collect::<Vec<_>>(),
    })))
}

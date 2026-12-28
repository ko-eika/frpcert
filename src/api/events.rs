//! 事件日志接口。

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;

use super::{ApiError, AppState, Authed};
use crate::events::{self, EventFilter, EventRow};

#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    pub limit: Option<i64>,
    pub domain_id: Option<i64>,
    pub level: Option<String>,
    /// 游标分页：返回 id 小于该值的事件（更早的一页）。
    pub before_id: Option<i64>,
}

/// `GET /api/events?limit=100&domain_id=&level=&before_id=`
///
/// 按 `id` 倒序返回；有更多时用最后一条的 `id` 作为下一次的 `before_id`。
pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<EventsQuery>,
    _authed: Authed,
) -> Result<Json<Vec<EventRow>>, ApiError> {
    let filter = EventFilter {
        limit: query.limit.unwrap_or(50),
        domain_id: query.domain_id,
        level: query.level,
        before_id: query.before_id,
    };
    Ok(Json(events::list(&state.db, &filter).await?))
}

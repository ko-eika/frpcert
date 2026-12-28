//! 总览接口：域名/证书统计 + 最近事件。
//!
//! M1 版本先返回真实统计；frpc 运行状态在 M4 接入守护进程后填充。

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::FromRow;

use super::{ApiError, AppState, Authed, VERSION};
use crate::events::{self, EventRow};
use crate::frpc::FrpcStatus;

#[derive(Debug, FromRow)]
struct DomainStatRow {
    enabled: i64,
    cert_not_after: Option<String>,
    last_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DomainStats {
    pub total: i64,
    pub enabled: i64,
    /// 剩余天数低于续签阈值（未过期）。
    pub expiring: i64,
    pub expired: i64,
    /// 最近一次签发/续签失败（`last_error` 非空）。
    pub error: i64,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub version: &'static str,
    pub frpc: FrpcStatus,
    pub domains: DomainStats,
    pub recent_events: Vec<EventRow>,
    pub server_time: String,
}

/// `GET /api/overview`
pub async fn overview(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Overview>, ApiError> {
    let rows: Vec<DomainStatRow> =
        sqlx::query_as("SELECT enabled, cert_not_after, last_error FROM domains")
            .fetch_all(&state.db)
            .await?;

    let now = Utc::now();
    let renew_days = state.renew_days().await;
    let threshold = now + Duration::days(renew_days);
    let mut stats = DomainStats {
        total: 0,
        enabled: 0,
        expiring: 0,
        expired: 0,
        error: 0,
    };
    for row in &rows {
        stats.total += 1;
        if row.enabled != 0 {
            stats.enabled += 1;
        }
        if row.last_error.as_deref().is_some_and(|err| !err.is_empty()) {
            stats.error += 1;
        }
        let not_after = row
            .cert_not_after
            .as_deref()
            .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
            .map(|time| time.with_timezone(&Utc));
        if let Some(not_after) = not_after {
            if not_after <= now {
                stats.expired += 1;
            } else if not_after <= threshold {
                stats.expiring += 1;
            }
        }
    }

    let recent_events = events::recent(&state.db, 10).await?;

    Ok(Json(Overview {
        version: VERSION,
        frpc: state.frpc.status(),
        domains: stats,
        recent_events,
        server_time: crate::db::now_iso(),
    }))
}

//! 事件日志：写入在 [`crate::db::log_event`]，这里负责查询。

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct EventRow {
    pub id: i64,
    pub domain_id: Option<i64>,
    pub level: String,
    pub message: String,
    /// 英文文案；2026-12-29 之前的旧事件为空串（前端回退中文）。
    pub message_en: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct EventFilter {
    pub limit: i64,
    pub domain_id: Option<i64>,
    pub level: Option<String>,
    /// 游标分页：只返回 id 小于该值的事件（按时间倒序的「更早一页」）。
    pub before_id: Option<i64>,
}

/// 按时间倒序查询事件；`level` 只接受 `info` / `warn` / `error`。
pub async fn list(pool: &SqlitePool, filter: &EventFilter) -> Result<Vec<EventRow>, sqlx::Error> {
    let limit = filter.limit.clamp(1, 500);
    let mut builder = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id, domain_id, level, message, message_en, created_at FROM events",
    );
    let mut has_where = false;
    if let Some(domain_id) = filter.domain_id {
        builder.push(if has_where { " AND " } else { " WHERE " });
        builder.push("domain_id = ").push_bind(domain_id);
        has_where = true;
    }
    if let Some(level) = filter
        .level
        .as_deref()
        .filter(|level| matches!(*level, "info" | "warn" | "error"))
    {
        builder.push(if has_where { " AND " } else { " WHERE " });
        builder.push("level = ").push_bind(level.to_string());
        has_where = true;
    }
    if let Some(before_id) = filter.before_id {
        builder.push(if has_where { " AND " } else { " WHERE " });
        builder.push("id < ").push_bind(before_id);
    }
    builder.push(" ORDER BY id DESC LIMIT ").push_bind(limit);
    builder.build_query_as().fetch_all(pool).await
}

/// 清理 `created_at` 早于 `retention_days` 天前的事件（保留天数来自系统设置），返回删除条数。
pub async fn purge_expired(
    pool: &SqlitePool,
    retention_days: i64,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let days = retention_days.max(crate::settings::MIN_EVENTS_RETENTION_DAYS);
    let cutoff = now - chrono::Duration::days(days);
    let cutoff_iso = cutoff.to_rfc3339_opts(SecondsFormat::Secs, true);
    let result = sqlx::query("DELETE FROM events WHERE created_at < ?")
        .bind(cutoff_iso)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

pub async fn recent(pool: &SqlitePool, limit: i64) -> Result<Vec<EventRow>, sqlx::Error> {
    list(
        pool,
        &EventFilter {
            limit,
            domain_id: None,
            level: None,
            before_id: None,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn purge_expired_only_deletes_events_older_than_retention() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(dir.path()).await.unwrap();
        for (message, created_at) in [
            ("很旧的事件", "2026-01-01T00:00:00Z"),
            ("正好在保留期边界", "2026-03-01T00:00:00Z"),
            ("保留期内的事件", "2026-03-20T00:00:00Z"),
            ("刚刚的事件", "2026-03-31T23:00:00Z"),
        ] {
            sqlx::query("INSERT INTO events (domain_id, level, message, created_at) VALUES (NULL, 'info', ?, ?)")
                .bind(message)
                .bind(created_at)
                .execute(&pool)
                .await
                .unwrap();
        }
        let now = DateTime::parse_from_rfc3339("2026-04-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        // 保留 31 天：cutoff = 2026-03-01T00:00:00Z，严格小于 cutoff 的才删除
        let deleted = purge_expired(&pool, 31, now).await.unwrap();
        assert_eq!(deleted, 1);
        let left: Vec<String> = sqlx::query_scalar("SELECT message FROM events ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(
            left,
            vec!["正好在保留期边界", "保留期内的事件", "刚刚的事件"]
        );
        // 保留 1 天：3 月 20 日及更早的都被清理
        let deleted = purge_expired(&pool, 1, now).await.unwrap();
        assert_eq!(deleted, 2);
        let left: Vec<String> = sqlx::query_scalar("SELECT message FROM events ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(left, vec!["刚刚的事件"]);
        pool.close().await;
    }
}

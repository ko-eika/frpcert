//! SQLite 连接、迁移与事件日志。

use std::path::Path;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

pub type Db = SqlitePool;

/// 打开 `<data_dir>/app.db`，自动建目录并执行 `migrations/` 下的迁移。
pub async fn open(data_dir: &Path) -> anyhow::Result<Db> {
    std::fs::create_dir_all(data_dir)?;
    restrict_data_dir_permissions(data_dir)?;
    let path = data_dir.join("app.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// 数据目录里有 SQLite、证书私钥与 ACME 账户密钥，统一收紧到 0700（见 PLAN §10）。
fn restrict_data_dir_permissions(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// 当前时间的 UTC ISO8601 字符串（秒精度，带 `Z`），数据库里的时间统一用它。
pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// 追加一条事件日志。`message` 为中文（兼容旧事件与 Webhook 通知），`message_en` 为英文文案。
/// 写失败只告警，不影响主流程。
pub async fn log_event(
    pool: &Db,
    domain_id: Option<i64>,
    level: &str,
    message: &str,
    message_en: &str,
) {
    let result = sqlx::query(
        "INSERT INTO events (domain_id, level, message, message_en, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(domain_id)
    .bind(level)
    .bind(message)
    .bind(message_en)
    .bind(now_iso())
    .execute(pool)
    .await;
    if let Err(err) = result {
        tracing::warn!(%err, "写入事件日志失败");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn open_creates_db_and_restricts_data_dir_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("nested/data");
        let pool = open(&data_dir).await.unwrap();
        assert!(data_dir.join("app.db").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        pool.close().await;
    }
}

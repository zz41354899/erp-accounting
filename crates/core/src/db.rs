use std::path::Path;
use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::CoreResult;

/// 開啟（必要時建立）SQLite 檔案並執行 migration。
pub async fn open(path: &Path) -> CoreResult<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full);
    let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;
    migrate(&pool).await?;
    crate::chart::ensure_initialized(&pool).await?;
    Ok(pool)
}

/// 測試用的記憶體資料庫。
pub async fn open_in_memory() -> CoreResult<SqlitePool> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;
    migrate(&pool).await?;
    crate::chart::ensure_initialized(&pool).await?;
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> CoreResult<()> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}

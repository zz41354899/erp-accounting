//! 備份與還原。
//!
//! 備份用 SQLite 的 `VACUUM INTO` 產生一致的單一檔案。
//! 還原不在執行中替換資料庫：先驗證上傳的檔案，存成「待還原」，
//! 下次啟動時才換上，原本的資料庫會另存一份，不會被覆蓋。

use std::path::{Path, PathBuf};
use std::str::FromStr;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, SqlitePool};

use crate::{CoreError, CoreResult};

pub async fn backup_to(pool: &SqlitePool, dest: &Path) -> CoreResult<()> {
    if dest.exists() {
        return Err(CoreError::Invalid(format!("備份檔已存在：{}", dest.display())));
    }
    sqlx::query("VACUUM INTO ?").bind(dest.to_string_lossy().to_string()).execute(pool).await?;
    sqlx::query("INSERT INTO audit_log (action, entity, detail) VALUES ('backup.create', 'database', json_object('file', ?))")
        .bind(dest.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
        .execute(pool)
        .await?;
    Ok(())
}

/// 檢查檔案是不是完整、可用的本系統資料庫。回傳傳票數量。
pub async fn validate(path: &Path) -> CoreResult<i64> {
    let mut conn = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
        .read_only(true)
        .connect()
        .await
        .map_err(|_| CoreError::Invalid("不是有效的 SQLite 檔案".into()))?;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut conn)
        .await
        .map_err(|_| CoreError::Invalid("不是有效的 SQLite 檔案".into()))?;
    if check != "ok" {
        return Err(CoreError::Invalid(format!("資料庫完整性檢查失敗：{check}")));
    }
    let tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('journal_entries','journal_lines','accounts','_sqlx_migrations')",
    )
    .fetch_one(&mut conn)
    .await?;
    if tables != 4 {
        return Err(CoreError::Invalid("這不是本系統的備份檔".into()));
    }
    let max_version: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations").fetch_one(&mut conn).await?;
    let ours = sqlx::migrate!("./migrations").iter().map(|m| m.version).max().unwrap_or(0);
    if max_version > ours {
        return Err(CoreError::Invalid("備份檔來自較新版本的程式，請先更新程式".into()));
    }
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries").fetch_one(&mut conn).await?)
}

pub fn pending_path(db: &Path) -> PathBuf {
    let mut p = db.as_os_str().to_owned();
    p.push(".restore-pending");
    PathBuf::from(p)
}

/// 驗證並存成待還原檔，下次啟動時生效。
pub async fn stage_restore(db: &Path, bytes: &[u8]) -> CoreResult<i64> {
    let pending = pending_path(db);
    let tmp = pending.with_extension("upload");
    std::fs::write(&tmp, bytes).map_err(|e| CoreError::Invalid(e.to_string()))?;
    match validate(&tmp).await {
        Ok(n) => {
            std::fs::rename(&tmp, &pending).map_err(|e| CoreError::Invalid(e.to_string()))?;
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// 啟動時呼叫：若有待還原檔，先把目前的資料庫改名保存，再換上待還原檔。
/// 回傳原資料庫的保存位置。
pub fn apply_pending(db: &Path) -> std::io::Result<Option<PathBuf>> {
    let pending = pending_path(db);
    if !pending.exists() {
        return Ok(None);
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let saved = db.with_file_name(format!(
        "{}-before-restore-{stamp}.db",
        db.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "ledger".into())
    ));
    if db.exists() {
        std::fs::rename(db, &saved)?;
        for ext in ["-wal", "-shm"] {
            let mut side = db.as_os_str().to_owned();
            side.push(ext);
            let side = PathBuf::from(side);
            if side.exists() {
                let mut to = saved.as_os_str().to_owned();
                to.push(ext);
                std::fs::rename(&side, PathBuf::from(to))?;
            }
        }
    }
    std::fs::rename(&pending, db)?;
    Ok(Some(saved))
}

/// 建立全新的空白帳本，下次啟動時換上；目前的帳本會改名保存，不會刪除。
pub async fn stage_new_book(db: &Path) -> CoreResult<()> {
    let pending = pending_path(db);
    let tmp = pending.with_extension("new");
    for p in [&tmp, &pending] {
        if p.exists() {
            std::fs::remove_file(p).map_err(|e| CoreError::Invalid(e.to_string()))?;
        }
    }
    let pool = crate::db::open(&tmp).await?;
    pool.close().await;
    std::fs::rename(&tmp, &pending).map_err(|e| CoreError::Invalid(e.to_string()))?;
    Ok(())
}

//! 多帳本：同一個資料夾裡的每個 `.db` 檔就是一本帳（一家公司）。
//!
//! 目前開啟的帳本記在資料夾裡的 `active-book` 檔（只存檔名）；沒有這個檔時開啟預設的資料庫檔。
//! 切換帳本或建立新帳本後，伺服器重新啟動並開啟選定的檔案。帳本不會被刪除或覆蓋。

use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Serialize;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::ConnectOptions;

use crate::{CoreError, CoreResult};

const POINTER: &str = "active-book";

fn dir_of(default: &Path) -> PathBuf {
    default.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}

/// 只接受同一資料夾裡的 `.db` 檔名，不接受路徑。
fn checked_name(name: &str) -> CoreResult<&str> {
    let ok = name.ends_with(".db") && !name.contains(['/', '\\']) && !name.starts_with('.') && name.len() <= 200;
    if ok {
        Ok(name)
    } else {
        Err(CoreError::Invalid("帳本檔名不正確".into()))
    }
}

/// 目前要開啟的帳本路徑。
pub fn active_path(default: &Path) -> PathBuf {
    let dir = dir_of(default);
    if let Ok(name) = std::fs::read_to_string(dir.join(POINTER)) {
        let name = name.trim();
        if checked_name(name).is_ok() && dir.join(name).exists() {
            return dir.join(name);
        }
    }
    default.to_path_buf()
}

#[derive(Debug, Clone, Serialize)]
pub struct BookInfo {
    pub file: String,
    pub company_name: String,
    pub company_tax_id: String,
    pub industry: String,
    pub entries: i64,
    pub last_entry_date: Option<String>,
    pub size: u64,
    pub modified: Option<String>,
    pub active: bool,
}

async fn read_info(path: &Path) -> Option<(String, String, String, i64, Option<String>)> {
    let mut conn = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display())).ok()?.read_only(true).connect().await.ok()?;
    let get = |k: &'static str| sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?").bind(k);
    let name = get("company_name").fetch_optional(&mut conn).await.ok()?.unwrap_or_default();
    let tax_id = get("company_tax_id").fetch_optional(&mut conn).await.ok().flatten().unwrap_or_default();
    let industry = get("industry").fetch_optional(&mut conn).await.ok().flatten().unwrap_or_default();
    let entries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE status = 'posted'").fetch_one(&mut conn).await.ok()?;
    let last: Option<String> = sqlx::query_scalar("SELECT MAX(entry_date) FROM journal_entries WHERE status = 'posted'").fetch_one(&mut conn).await.ok()?;
    Some((name, tax_id, industry, entries, last))
}

/// 列出資料夾裡所有可用的帳本（不是本系統資料庫的檔案會略過）。
pub async fn list(default: &Path, active: &Path) -> CoreResult<Vec<BookInfo>> {
    let dir = dir_of(default);
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).map_err(|e| CoreError::Invalid(e.to_string()))? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if checked_name(&name).is_err() || !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = e.path();
        let Some((company_name, company_tax_id, industry, entries, last_entry_date)) = read_info(&path).await else { continue };
        let meta = e.metadata().ok();
        out.push(BookInfo {
            active: path == active,
            file: name,
            company_name,
            company_tax_id,
            industry,
            entries,
            last_entry_date,
            size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: meta
                .and_then(|m| m.modified().ok())
                .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()),
        });
    }
    out.sort_by(|a, b| b.active.cmp(&a.active).then(b.modified.cmp(&a.modified)));
    Ok(out)
}

/// 指定下次啟動要開啟的帳本。
pub async fn switch_to(default: &Path, file: &str) -> CoreResult<()> {
    let dir = dir_of(default);
    let name = checked_name(file.trim())?;
    let path = dir.join(name);
    if !path.exists() {
        return Err(CoreError::Invalid(format!("找不到帳本 {name}")));
    }
    crate::backup::validate(&path).await?;
    std::fs::write(dir.join(POINTER), name).map_err(|e| CoreError::Invalid(e.to_string()))?;
    Ok(())
}

/// 建立一本空白帳本並設為下次啟動要開啟的帳本，回傳檔名。目前的帳本原封不動。
pub async fn create(default: &Path, company_name: &str) -> CoreResult<String> {
    let dir = dir_of(default);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = format!("book-{stamp}.db");
    let path = dir.join(&name);
    if path.exists() {
        return Err(CoreError::Invalid("請稍後再試".into()));
    }
    let pool = crate::db::open(&path).await?;
    if !company_name.trim().is_empty() {
        crate::settings::set(&pool, "company_name", company_name.trim()).await?;
    }
    pool.close().await;
    std::fs::write(dir.join(POINTER), &name).map_err(|e| CoreError::Invalid(e.to_string()))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn create_list_and_switch() {
        let dir = std::env::temp_dir().join(format!("erp-books-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let default = dir.join("ledger.db");
        crate::db::open(&default).await.unwrap().close().await;
        std::fs::write(dir.join("notes.db"), b"not sqlite").unwrap();
        assert_eq!(active_path(&default), default);

        let name = create(&default, "第二家公司").await.unwrap();
        let active = active_path(&default);
        assert_eq!(active, dir.join(&name));
        let books = list(&default, &active).await.unwrap();
        assert_eq!(books.len(), 2, "不是帳本的檔案要略過");
        assert!(books[0].active && books[0].company_name == "第二家公司");

        switch_to(&default, "ledger.db").await.unwrap();
        assert_eq!(active_path(&default), default);
        assert!(switch_to(&default, "../etc/passwd.db").await.is_err());
        assert!(switch_to(&default, "notes.db").await.is_err());
        assert!(switch_to(&default, "missing.db").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

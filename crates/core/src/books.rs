//! 多帳本：同一個資料夾裡的每個 `.db` 檔就是一本帳（一家公司）。
//!
//! 目前開啟的帳本記在資料夾裡的 `active-book` 檔（只存檔名）；沒有這個檔時開啟預設的資料庫檔。
//! 切換帳本或建立新帳本後，伺服器重新啟動並開啟選定的檔案。
//! 刪除帳本不會真的刪檔，而是搬到資料夾裡的 `deleted-books/`，需要時可以搬回來。

use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::Connection;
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
    let mut conn = SqliteConnectOptions::new().filename(path).read_only(true).connect().await.ok()?;
    let get = |k: &'static str| sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?").bind(k);
    let name = get("company_name").fetch_optional(&mut conn).await.ok()?.unwrap_or_default();
    let tax_id = get("company_tax_id").fetch_optional(&mut conn).await.ok().flatten().unwrap_or_default();
    let industry = get("industry").fetch_optional(&mut conn).await.ok().flatten().unwrap_or_default();
    let entries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE status = 'posted'").fetch_one(&mut conn).await.ok()?;
    let last: Option<String> = sqlx::query_scalar("SELECT MAX(entry_date) FROM journal_entries WHERE status = 'posted'").fetch_one(&mut conn).await.ok()?;
    let _ = conn.close().await;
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

pub const TRASH: &str = "deleted-books";

/// 刪除（搬走）一本不是目前使用中的帳本。`confirm` 必須是該帳本的公司名稱（未命名時為檔名）。
/// 回傳搬移後的完整路徑。
pub async fn remove(active: &Path, file: &str, confirm: &str) -> CoreResult<PathBuf> {
    let dir = dir_of(active);
    let name = checked_name(file.trim())?;
    let path = dir.join(name);
    if active.file_name().map(|f| f.to_string_lossy() == name).unwrap_or(false) {
        return Err(CoreError::Invalid("不能刪除目前使用中的帳本，請先切換到其他帳本".into()));
    }
    if !path.is_file() {
        return Err(CoreError::Invalid(format!("找不到帳本 {name}")));
    }
    let company = read_info(&path).await.map(|i| i.0).unwrap_or_default();
    let expected = if company.trim().is_empty() { name.to_string() } else { company.trim().to_string() };
    if confirm.trim() != expected {
        return Err(CoreError::Invalid(format!("請輸入「{expected}」確認刪除")));
    }
    let trash = dir.join(TRASH);
    std::fs::create_dir_all(&trash).map_err(|e| CoreError::Invalid(e.to_string()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let dest = trash.join(format!("{}-{stamp}.db", name.trim_end_matches(".db")));
    std::fs::rename(&path, &dest).map_err(|e| CoreError::Invalid(format!("無法搬移帳本：{e}")))?;
    // WAL 模式的附屬檔一起搬走
    for ext in ["-wal", "-shm"] {
        let side = dir.join(format!("{name}{ext}"));
        if side.exists() {
            let mut d = dest.as_os_str().to_owned();
            d.push(ext);
            let _ = std::fs::rename(&side, PathBuf::from(d));
        }
    }
    // 指標指到被刪的帳本時清掉，下次啟動回到預設帳本
    if std::fs::read_to_string(dir.join(POINTER)).map(|p| p.trim() == name).unwrap_or(false) {
        let _ = std::fs::remove_file(dir.join(POINTER));
    }
    Ok(dest)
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

        // 目前使用 ledger.db：不能刪自己；刪另一本要輸入公司名稱
        assert!(remove(&default, "ledger.db", "").await.is_err());
        assert!(remove(&default, &name, "錯的名稱").await.is_err());
        let dest = remove(&default, &name, "第二家公司").await.unwrap();
        assert!(dest.starts_with(dir.join(TRASH)) && dest.exists());
        assert!(!dir.join(&name).exists());
        assert_eq!(list(&default, &default).await.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

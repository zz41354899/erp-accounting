//! 會計應用服務：傳票草稿、過帳、沖銷、試算、關帳。
//! HTTP、Tauri command 等傳輸層都只呼叫這裡。

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::{Row, Sqlite, SqlitePool, Transaction};

use crate::custom_fields::{self, Entity};
use crate::journal::{JournalDraft, JournalLineDraft};
use crate::{CoreError, CoreResult, Money};

pub type Tx<'a> = Transaction<'a, Sqlite>;

#[derive(Debug, Clone, Serialize)]
pub struct PostedEntry {
    pub id: i64,
    pub entry_no: String,
    pub period: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct EntrySummary {
    pub id: i64,
    pub status: String,
    pub entry_no: Option<String>,
    pub entry_date: String,
    pub description: String,
    pub source: String,
    pub reverses_id: Option<i64>,
    pub reversed_by: Option<i64>,
    pub amount: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryLine {
    pub line_no: i64,
    pub account_code: String,
    pub account_name: String,
    pub debit: Money,
    pub credit: Money,
    pub memo: Option<String>,
    pub dimensions: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryDetail {
    #[serde(flatten)]
    pub summary: EntrySummary,
    pub extra: serde_json::Value,
    pub posted_at: Option<String>,
    pub lines: Vec<EntryLine>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct EntryFilter {
    pub status: Option<String>,
    pub period: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TrialBalanceRow {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub debit: Money,
    pub credit: Money,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Period {
    pub period: String,
    pub status: String,
    pub closed_at: Option<String>,
}

#[derive(Clone)]
pub struct Ledger {
    pool: SqlitePool,
}

const SUMMARY_SQL: &str = "SELECT e.id, e.status, e.entry_no, e.entry_date, e.description, e.source, e.reverses_id,
        (SELECT r.id FROM journal_entries r WHERE r.reverses_id = e.id) AS reversed_by,
        COALESCE((SELECT SUM(debit) FROM journal_lines WHERE entry_id = e.id), 0) AS amount
     FROM journal_entries e";

impl Ledger {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn periods(&self) -> CoreResult<Vec<Period>> {
        Ok(sqlx::query_as::<_, Period>("SELECT period, status, closed_at FROM periods ORDER BY period DESC")
            .fetch_all(&self.pool)
            .await?)
    }

    /// 直接過帳（草稿與過帳在同一筆交易內）。
    pub async fn post(&self, draft: &JournalDraft) -> CoreResult<PostedEntry> {
        let mut tx = self.pool.begin().await?;
        let posted = post_in_tx(&mut tx, draft).await?;
        tx.commit().await?;
        Ok(posted)
    }

    /// 儲存草稿。草稿可以不平衡，不影響任何報表。
    pub async fn save_draft(&self, draft: &JournalDraft) -> CoreResult<i64> {
        draft.validate_lines()?;
        let mut tx = self.pool.begin().await?;
        let id = insert_draft(&mut tx, draft, None).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn update_draft(&self, id: i64, draft: &JournalDraft) -> CoreResult<()> {
        draft.validate_lines()?;
        let mut tx = self.pool.begin().await?;
        ensure_draft(&mut tx, id).await?;
        delete_draft_rows(&mut tx, id).await?;
        sqlx::query("DELETE FROM journal_entries WHERE id = ?").bind(id).execute(&mut *tx).await?;
        insert_draft(&mut tx, draft, Some(id)).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete_draft(&self, id: i64) -> CoreResult<()> {
        let mut tx = self.pool.begin().await?;
        ensure_draft(&mut tx, id).await?;
        delete_draft_rows(&mut tx, id).await?;
        sqlx::query("DELETE FROM journal_entries WHERE id = ?").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn post_draft(&self, id: i64) -> CoreResult<PostedEntry> {
        let mut tx = self.pool.begin().await?;
        ensure_draft(&mut tx, id).await?;
        let draft = load_draft(&mut tx, id).await?;
        draft.validate()?;
        let posted = finalize(&mut tx, id, &draft.period()).await?;
        tx.commit().await?;
        Ok(posted)
    }

    /// 開立沖銷傳票：借貸對調，記在指定日期（必須是開放期間）。
    pub async fn reverse(&self, id: i64, date: NaiveDate, description: Option<String>) -> CoreResult<PostedEntry> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query("SELECT status, entry_no, reverses_id, entry_date, (SELECT COUNT(*) FROM journal_entries WHERE reverses_id = ?1) AS n FROM journal_entries WHERE id = ?1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| CoreError::EntryNotFound(id.to_string()))?;
        let status: String = row.get("status");
        let entry_no: Option<String> = row.get("entry_no");
        if status != "posted" {
            return Err(CoreError::Invalid("只能沖銷已過帳的傳票".into()));
        }
        let entry_no = entry_no.unwrap_or_default();
        if row.get::<Option<i64>, _>("reverses_id").is_some() || row.get::<i64, _>("n") > 0 {
            return Err(CoreError::AlreadyReversed(entry_no));
        }
        if date.to_string() < row.get::<String, _>("entry_date") {
            return Err(CoreError::Invalid("沖銷日期不能早於原傳票日期".into()));
        }
        let original = load_draft(&mut tx, id).await?;
        let lines = original
            .lines
            .into_iter()
            .map(|l| JournalLineDraft { debit: l.credit, credit: l.debit, ..l })
            .collect();
        let draft = JournalDraft {
            date,
            description: description.unwrap_or_else(|| format!("沖銷 {entry_no}：{}", original.description)),
            source: original.source,
            lines,
            extra: original.extra,
        };
        draft.validate()?;
        let new_id = insert_draft(&mut tx, &draft, None).await?;
        sqlx::query("UPDATE journal_entries SET reverses_id = ? WHERE id = ?").bind(id).bind(new_id).execute(&mut *tx).await?;
        let posted = finalize(&mut tx, new_id, &draft.period()).await?;
        tx.commit().await?;
        Ok(posted)
    }

    pub async fn entries(&self, f: &EntryFilter) -> CoreResult<Vec<EntrySummary>> {
        Ok(sqlx::query_as::<_, EntrySummary>(&format!(
            "{SUMMARY_SQL} WHERE (?1 IS NULL OR e.status = ?1) AND (?2 IS NULL OR e.period = ?2)
             ORDER BY e.entry_date DESC, e.id DESC LIMIT ?3"
        ))
        .bind(f.status.as_deref())
        .bind(f.period.as_deref())
        .bind(f.limit.unwrap_or(200).clamp(1, 5000))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn entry(&self, id: i64) -> CoreResult<EntryDetail> {
        let summary = sqlx::query_as::<_, EntrySummary>(&format!("{SUMMARY_SQL} WHERE e.id = ?"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| CoreError::EntryNotFound(id.to_string()))?;
        let (extra, posted_at): (String, Option<String>) =
            sqlx::query_as("SELECT extra, posted_at FROM journal_entries WHERE id = ?").bind(id).fetch_one(&self.pool).await?;
        let rows = sqlx::query(
            "SELECT l.id, l.line_no, a.code, a.name, l.debit, l.credit, l.memo
             FROM journal_lines l JOIN accounts a ON a.id = l.account_id WHERE l.entry_id = ? ORDER BY l.line_no",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let mut lines = Vec::with_capacity(rows.len());
        for r in rows {
            let dims: Vec<(String, String)> = sqlx::query_as(
                "SELECT t.code, v.code FROM journal_line_dimensions d
                 JOIN dimension_types t ON t.id = d.type_id JOIN dimension_values v ON v.id = d.value_id WHERE d.line_id = ?",
            )
            .bind(r.get::<i64, _>("id"))
            .fetch_all(&self.pool)
            .await?;
            lines.push(EntryLine {
                line_no: r.get("line_no"),
                account_code: r.get("code"),
                account_name: r.get("name"),
                debit: Money(r.get("debit")),
                credit: Money(r.get("credit")),
                memo: r.get("memo"),
                dimensions: dims.into_iter().collect(),
            });
        }
        Ok(EntryDetail { summary, extra: serde_json::from_str(&extra).unwrap_or_default(), posted_at, lines })
    }

    /// 試算表（截至指定期間，含），只計已過帳傳票。
    pub async fn trial_balance(&self, up_to_period: &str) -> CoreResult<Vec<TrialBalanceRow>> {
        Ok(sqlx::query_as::<_, TrialBalanceRow>(
            "SELECT a.code, a.name, a.kind, COALESCE(SUM(l.debit), 0) AS debit, COALESCE(SUM(l.credit), 0) AS credit
             FROM accounts a JOIN posted_lines l ON l.account_id = a.id
             WHERE l.period <= ?
             GROUP BY a.id ORDER BY a.code",
        )
        .bind(up_to_period)
        .fetch_all(&self.pool)
        .await?)
    }

    /// 關帳：寫入 period_balances 快照並永久鎖定期間。期間內不能留有草稿。
    pub async fn close_period(&self, period: &str) -> CoreResult<()> {
        let mut tx = self.pool.begin().await?;
        ensure_period_open(&mut tx, period).await?;
        let drafts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE period = ? AND status = 'draft'")
            .bind(period)
            .fetch_one(&mut *tx)
            .await?;
        if drafts > 0 {
            return Err(CoreError::Invalid(format!("期間 {period} 還有 {drafts} 張草稿，請先過帳或刪除")));
        }
        let earlier_open: Option<String> =
            sqlx::query_scalar("SELECT MIN(period) FROM periods WHERE period < ? AND status = 'open'")
                .bind(period)
                .fetch_one(&mut *tx)
                .await?;
        if let Some(p) = earlier_open {
            return Err(CoreError::Invalid(format!("請先關帳較早的期間 {p}")));
        }

        // 期末餘額 = 前期快照 closing + 本期借減貸（以借方為正）。
        sqlx::query(
            "INSERT INTO period_balances (period, account_id, debit_total, credit_total, closing)
             SELECT ?1, a.id, COALESCE(cur.d, 0), COALESCE(cur.c, 0),
                    COALESCE(prev.closing, 0) + COALESCE(cur.d, 0) - COALESCE(cur.c, 0)
             FROM accounts a
             LEFT JOIN (SELECT account_id, SUM(debit) AS d, SUM(credit) AS c FROM posted_lines WHERE period = ?1 GROUP BY account_id) cur
                    ON cur.account_id = a.id
             LEFT JOIN period_balances prev
                    ON prev.account_id = a.id AND prev.period = (SELECT MAX(period) FROM period_balances WHERE period < ?1)
             WHERE a.is_postable = 1",
        )
        .bind(period)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE periods SET status = 'closed', closed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE period = ?")
            .bind(period)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

impl Ledger {
    /// 年度結帳：把全年損益科目餘額結轉到「本期損益」，再轉入「累積盈虧」，
    /// 結帳傳票日期為 12/31，最後關閉 12 月。1–11 月必須已關帳。
    pub async fn close_year(&self, year: i32) -> CoreResult<Vec<PostedEntry>> {
        let dec = format!("{year}-12");
        let open_before: Option<String> = sqlx::query_scalar("SELECT MIN(period) FROM periods WHERE period >= ? AND period < ? AND status = 'open'")
            .bind(format!("{year}-01"))
            .bind(&dec)
            .fetch_one(&self.pool)
            .await?;
        if let Some(p) = open_before {
            return Err(CoreError::Invalid(format!("請先關帳 {p}，再做年度結帳")));
        }
        let drafts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE period = ? AND status = 'draft'")
            .bind(&dec)
            .fetch_one(&self.pool)
            .await?;
        if drafts > 0 {
            return Err(CoreError::Invalid(format!("{dec} 還有 {drafts} 張草稿，請先過帳或刪除")));
        }
        let mut tx = self.pool.begin().await?;
        ensure_period_open(&mut tx, &dec).await?;
        let done: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE source = ? AND period = ?")
            .bind(crate::reports::YEAR_END_SOURCE)
            .bind(&dec)
            .fetch_one(&mut *tx)
            .await?;
        if done > 0 {
            return Err(CoreError::Invalid(format!("{year} 年度已結帳")));
        }
        let profit_code = crate::chart::role_code(&mut *tx, "current_year_profit").await?;
        let retained_code = crate::chart::role_code(&mut *tx, "retained_earnings").await?;
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT a.code, SUM(l.debit) - SUM(l.credit) FROM posted_lines l JOIN accounts a ON a.id = l.account_id
             WHERE a.kind IN ('revenue','expense') AND l.entry_date <= ? GROUP BY a.id HAVING SUM(l.debit) - SUM(l.credit) <> 0 ORDER BY a.code",
        )
        .bind(format!("{year}-12-31"))
        .fetch_all(&mut *tx)
        .await?;
        let date = NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
        let mut posted = Vec::new();
        let net_dmc: i64 = rows.iter().map(|r| r.1).sum(); // 借方為正：正數代表淨損
        if !rows.is_empty() {
            let mut lines: Vec<JournalLineDraft> = rows
                .iter()
                .map(|(code, b)| if *b > 0 { JournalLineDraft::credit(code, Money(*b)) } else { JournalLineDraft::debit(code, Money(-b)) })
                .collect();
            if net_dmc > 0 {
                lines.push(JournalLineDraft::debit(&profit_code, Money(net_dmc)));
            } else if net_dmc < 0 {
                lines.push(JournalLineDraft::credit(&profit_code, Money(-net_dmc)));
            }
            let d = JournalDraft::new(date, format!("{year} 年度損益結轉"), crate::reports::YEAR_END_SOURCE, lines);
            posted.push(post_in_tx(&mut tx, &d).await?);
        }
        // 本期損益（含以前年度未轉者）轉入累積盈虧
        let profit_bal: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(l.debit) - SUM(l.credit), 0) FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
             JOIN accounts a ON a.id = l.account_id WHERE a.code = ? AND e.status = 'posted'",
        )
        .bind(&profit_code)
        .fetch_one(&mut *tx)
        .await?;
        if profit_bal != 0 {
            let lines = if profit_bal > 0 {
                vec![JournalLineDraft::debit(&retained_code, Money(profit_bal)), JournalLineDraft::credit(&profit_code, Money(profit_bal))]
            } else {
                vec![JournalLineDraft::debit(&profit_code, Money(-profit_bal)), JournalLineDraft::credit(&retained_code, Money(-profit_bal))]
            };
            let d = JournalDraft::new(date, format!("{year} 年度本期損益轉入累積盈虧"), crate::reports::YEAR_END_SOURCE, lines);
            posted.push(post_in_tx(&mut tx, &d).await?);
        }
        tx.commit().await?;
        self.close_period(&dec).await?;
        Ok(posted)
    }
}

/// 確保期間存在且開放。
pub async fn ensure_period_open(tx: &mut Tx<'_>, period: &str) -> CoreResult<()> {
    sqlx::query("INSERT OR IGNORE INTO periods (period) VALUES (?)").bind(period).execute(&mut **tx).await?;
    let status: String = sqlx::query_scalar("SELECT status FROM periods WHERE period = ?").bind(period).fetch_one(&mut **tx).await?;
    if status == "closed" {
        return Err(CoreError::PeriodClosed(period.into()));
    }
    Ok(())
}

async fn ensure_draft(tx: &mut Tx<'_>, id: i64) -> CoreResult<()> {
    let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT status, entry_no FROM journal_entries WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    match row {
        None => Err(CoreError::EntryNotFound(id.to_string())),
        Some((s, no)) if s == "posted" => Err(CoreError::EntryPosted(no.unwrap_or_default())),
        _ => Ok(()),
    }
}

async fn delete_draft_rows(tx: &mut Tx<'_>, id: i64) -> CoreResult<()> {
    sqlx::query("DELETE FROM journal_line_dimensions WHERE line_id IN (SELECT id FROM journal_lines WHERE entry_id = ?)")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM journal_lines WHERE entry_id = ?").bind(id).execute(&mut **tx).await?;
    Ok(())
}

/// 寫入草稿（傳票表頭、分錄、維度）。`id` 有值時沿用原編號（更新草稿）。
async fn insert_draft(tx: &mut Tx<'_>, draft: &JournalDraft, id: Option<i64>) -> CoreResult<i64> {
    let period = draft.period();
    ensure_period_open(tx, &period).await?;
    custom_fields::validate_conn(&mut **tx, Entity::JournalEntry, &draft.extra).await?;
    let entry_id: i64 = sqlx::query_scalar(
        "INSERT INTO journal_entries (id, entry_date, period, description, source, extra) VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(id)
    .bind(draft.date.to_string())
    .bind(&period)
    .bind(draft.description.trim())
    .bind(&draft.source)
    .bind(draft.extra.to_string())
    .fetch_one(&mut **tx)
    .await?;

    for (i, line) in draft.lines.iter().enumerate() {
        let row = sqlx::query("SELECT id, is_postable, is_active FROM accounts WHERE code = ?")
            .bind(&line.account_code)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| CoreError::AccountNotFound(line.account_code.clone()))?;
        if !row.get::<bool, _>("is_postable") || !row.get::<bool, _>("is_active") {
            return Err(CoreError::AccountNotPostable(line.account_code.clone()));
        }
        let line_id: i64 = sqlx::query_scalar(
            "INSERT INTO journal_lines (entry_id, line_no, account_id, debit, credit, memo) VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(entry_id)
        .bind(i as i64 + 1)
        .bind(row.get::<i64, _>("id"))
        .bind(line.debit)
        .bind(line.credit)
        .bind(&line.memo)
        .fetch_one(&mut **tx)
        .await?;
        for (ty, val) in &line.dimensions {
            let ids: Option<(i64, i64)> = sqlx::query_as(
                "SELECT t.id, v.id FROM dimension_types t JOIN dimension_values v ON v.type_id = t.id
                 WHERE t.code = ? AND v.code = ? AND v.is_active = 1",
            )
            .bind(ty)
            .bind(val)
            .fetch_optional(&mut **tx)
            .await?;
            let (type_id, value_id) = ids.ok_or_else(|| CoreError::DimensionNotFound(format!("{ty}:{val}")))?;
            sqlx::query("INSERT INTO journal_line_dimensions (line_id, type_id, value_id) VALUES (?, ?, ?)")
                .bind(line_id)
                .bind(type_id)
                .bind(value_id)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(entry_id)
}

async fn load_draft(tx: &mut Tx<'_>, id: i64) -> CoreResult<JournalDraft> {
    let (date, description, source, extra): (String, String, String, String) =
        sqlx::query_as("SELECT entry_date, description, source, extra FROM journal_entries WHERE id = ?")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    let rows = sqlx::query(
        "SELECT l.id, a.code, l.debit, l.credit, l.memo FROM journal_lines l JOIN accounts a ON a.id = l.account_id
         WHERE l.entry_id = ? ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await?;
    let mut lines = Vec::new();
    for r in rows {
        let dims: Vec<(String, String)> = sqlx::query_as(
            "SELECT t.code, v.code FROM journal_line_dimensions d JOIN dimension_types t ON t.id = d.type_id
             JOIN dimension_values v ON v.id = d.value_id WHERE d.line_id = ?",
        )
        .bind(r.get::<i64, _>("id"))
        .fetch_all(&mut **tx)
        .await?;
        lines.push(JournalLineDraft {
            account_code: r.get("code"),
            debit: Money(r.get("debit")),
            credit: Money(r.get("credit")),
            memo: r.get("memo"),
            dimensions: dims.into_iter().collect(),
        });
    }
    Ok(JournalDraft {
        date: NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|e| CoreError::Invalid(e.to_string()))?,
        description,
        source,
        lines,
        extra: serde_json::from_str(&extra).unwrap_or_default(),
    })
}

/// 草稿 → 已過帳：編傳票號碼並更新狀態（資料庫 trigger 會再檢查借貸平衡）。
async fn finalize(tx: &mut Tx<'_>, id: i64, period: &str) -> CoreResult<PostedEntry> {
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM journal_entries WHERE period = ? AND entry_no IS NOT NULL")
        .bind(period)
        .fetch_one(&mut **tx)
        .await?;
    let entry_no = format!("{}-{:04}", period.replace('-', ""), seq);
    sqlx::query("UPDATE journal_entries SET status = 'posted', entry_no = ?, posted_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?")
        .bind(&entry_no)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(PostedEntry { id, entry_no, period: period.into() })
}

/// 在呼叫端的交易內驗證並過帳，供應收應付、產業模組等流程把單據與傳票一起寫入。
pub async fn post_in_tx(tx: &mut Tx<'_>, draft: &JournalDraft) -> CoreResult<PostedEntry> {
    draft.validate()?;
    let id = insert_draft(tx, draft, None).await?;
    finalize(tx, id, &draft.period()).await
}

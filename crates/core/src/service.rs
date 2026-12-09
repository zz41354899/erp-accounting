//! 會計應用服務。HTTP、Tauri command 等傳輸層都只呼叫這裡。

use serde::Serialize;
use sqlx::{Row, Sqlite, SqlitePool, Transaction};

pub type Tx<'a> = Transaction<'a, Sqlite>;

use crate::journal::JournalDraft;
use crate::{CoreError, CoreResult, Money};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub kind: String,
    pub parent_id: Option<i64>,
    pub is_postable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PostedEntry {
    pub id: i64,
    pub entry_no: String,
    pub period: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct EntrySummary {
    pub id: i64,
    pub entry_no: String,
    pub entry_date: String,
    pub description: String,
    pub source: String,
    pub amount: Money,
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

impl Ledger {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn accounts(&self) -> CoreResult<Vec<Account>> {
        Ok(sqlx::query_as::<_, Account>(
            "SELECT id, code, name, kind, parent_id, is_postable FROM accounts WHERE is_active = 1 ORDER BY code",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn periods(&self) -> CoreResult<Vec<Period>> {
        Ok(sqlx::query_as::<_, Period>("SELECT period, status, closed_at FROM periods ORDER BY period DESC")
            .fetch_all(&self.pool)
            .await?)
    }

    /// 驗證並過帳一張傳票。整個動作在單一交易內完成。
    pub async fn post(&self, draft: &JournalDraft) -> CoreResult<PostedEntry> {
        let mut tx = self.pool.begin().await?;
        let posted = post_in_tx(&mut tx, draft).await?;
        tx.commit().await?;
        Ok(posted)
    }

    pub async fn recent_entries(&self, limit: i64) -> CoreResult<Vec<EntrySummary>> {
        Ok(sqlx::query_as::<_, EntrySummary>(
            "SELECT e.id, e.entry_no, e.entry_date, e.description, e.source,
                    COALESCE(SUM(l.debit), 0) AS amount
             FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
             GROUP BY e.id ORDER BY e.entry_date DESC, e.id DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// 試算表（截至指定期間，含）。
    pub async fn trial_balance(&self, up_to_period: &str) -> CoreResult<Vec<TrialBalanceRow>> {
        Ok(sqlx::query_as::<_, TrialBalanceRow>(
            "SELECT a.code, a.name, a.kind,
                    COALESCE(SUM(l.debit), 0)  AS debit,
                    COALESCE(SUM(l.credit), 0) AS credit
             FROM accounts a
             JOIN journal_lines l   ON l.account_id = a.id
             JOIN journal_entries e ON e.id = l.entry_id
             WHERE e.period <= ?
             GROUP BY a.id ORDER BY a.code",
        )
        .bind(up_to_period)
        .fetch_all(&self.pool)
        .await?)
    }

    /// 關帳：寫入 period_balances 快照並永久鎖定期間。
    pub async fn close_period(&self, period: &str) -> CoreResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT OR IGNORE INTO periods (period) VALUES (?)")
            .bind(period)
            .execute(&mut *tx)
            .await?;
        let status: String = sqlx::query_scalar("SELECT status FROM periods WHERE period = ?")
            .bind(period)
            .fetch_one(&mut *tx)
            .await?;
        if status == "closed" {
            return Err(CoreError::PeriodClosed(period.to_string()));
        }

        // 期末餘額 = 前期快照 closing + 本期借減貸（以借方為正）。
        sqlx::query(
            "INSERT INTO period_balances (period, account_id, debit_total, credit_total, closing)
             SELECT ?1, a.id,
                    COALESCE(cur.d, 0), COALESCE(cur.c, 0),
                    COALESCE(prev.closing, 0) + COALESCE(cur.d, 0) - COALESCE(cur.c, 0)
             FROM accounts a
             LEFT JOIN (
                 SELECT l.account_id, SUM(l.debit) AS d, SUM(l.credit) AS c
                 FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
                 WHERE e.period = ?1 GROUP BY l.account_id
             ) cur ON cur.account_id = a.id
             LEFT JOIN period_balances prev
                 ON prev.account_id = a.id
                AND prev.period = (SELECT MAX(period) FROM period_balances WHERE period < ?1)
             WHERE a.is_postable = 1",
        )
        .bind(period)
        .execute(&mut *tx)
        .await?;

        sqlx::query("UPDATE periods SET status = 'closed', closed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE period = ?")
            .bind(period)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit_log (action, detail) VALUES ('period.close', json_object('period', ?))")
            .bind(period)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}


/// 在呼叫端的交易內驗證並過帳，供應收應付等流程把單據與傳票一起寫入。
pub async fn post_in_tx(tx: &mut Tx<'_>, draft: &JournalDraft) -> CoreResult<PostedEntry> {
    draft.validate()?;
    let period = draft.period();

        sqlx::query("INSERT OR IGNORE INTO periods (period) VALUES (?)")
            .bind(&period)
            .execute(&mut **tx)
            .await?;
        let status: String = sqlx::query_scalar("SELECT status FROM periods WHERE period = ?")
            .bind(&period)
            .fetch_one(&mut **tx)
            .await?;
        if status == "closed" {
            return Err(CoreError::PeriodClosed(period));
        }

        let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM journal_entries WHERE period = ?")
            .bind(&period)
            .fetch_one(&mut **tx)
            .await?;
        let entry_no = format!("{}-{:04}", period.replace('-', ""), seq);

        let entry_id: i64 = sqlx::query_scalar(
            "INSERT INTO journal_entries (entry_no, entry_date, period, description, source)
             VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(&entry_no)
        .bind(draft.date.to_string())
        .bind(&period)
        .bind(&draft.description)
        .bind(&draft.source)
        .fetch_one(&mut **tx)
        .await?;

        for (i, line) in draft.lines.iter().enumerate() {
            let row = sqlx::query("SELECT id, is_postable FROM accounts WHERE code = ? AND is_active = 1")
                .bind(&line.account_code)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(|| CoreError::AccountNotFound(line.account_code.clone()))?;
            let account_id: i64 = row.get("id");
            let postable: bool = row.get("is_postable");
            if !postable {
                return Err(CoreError::AccountNotPostable(line.account_code.clone()));
            }
            sqlx::query(
                "INSERT INTO journal_lines (entry_id, line_no, account_id, debit, credit, memo)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(entry_id)
            .bind(i as i64 + 1)
            .bind(account_id)
            .bind(line.debit)
            .bind(line.credit)
            .bind(&line.memo)
            .execute(&mut **tx)
            .await?;
        }

        sqlx::query("INSERT INTO audit_log (action, detail) VALUES ('journal.post', json_object('entry_no', ?, 'source', ?))")
            .bind(&entry_no)
            .bind(&draft.source)
            .execute(&mut **tx)
            .await?;

    Ok(PostedEntry { id: entry_id, entry_no, period })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::journal::JournalLineDraft;
    use chrono::NaiveDate;

    fn sale(day: u32, amount: i64) -> JournalDraft {
        JournalDraft {
            date: NaiveDate::from_ymd_opt(2026, 11, day).unwrap(),
            description: "現金銷貨".into(),
            source: "manual".into(),
            lines: vec![
                JournalLineDraft { account_code: "1111".into(), debit: Money(amount), credit: Money(0), memo: None },
                JournalLineDraft { account_code: "4111".into(), debit: Money(0), credit: Money(amount), memo: None },
            ],
        }
    }

    #[tokio::test]
    async fn post_and_trial_balance() {
        let ledger = Ledger::new(open_in_memory().await.unwrap());
        let e = ledger.post(&sale(1, 10_000)).await.unwrap();
        assert_eq!(e.entry_no, "202611-0001");
        let tb = ledger.trial_balance("2026-11").await.unwrap();
        let d: i64 = tb.iter().map(|r| r.debit.0).sum();
        let c: i64 = tb.iter().map(|r| r.credit.0).sum();
        assert_eq!(d, c);
        assert_eq!(d, 10_000);
    }

    #[tokio::test]
    async fn closed_period_is_locked() {
        let ledger = Ledger::new(open_in_memory().await.unwrap());
        ledger.post(&sale(1, 500)).await.unwrap();
        ledger.close_period("2026-11").await.unwrap();
        assert!(matches!(ledger.post(&sale(2, 500)).await, Err(CoreError::PeriodClosed(_))));
        assert!(matches!(ledger.close_period("2026-11").await, Err(CoreError::PeriodClosed(_))));
        // 資料庫層也擋住重新開啟與竄改
        assert!(sqlx::query("UPDATE periods SET status='open' WHERE period='2026-11'").execute(ledger.pool()).await.is_err());
        assert!(sqlx::query("UPDATE journal_lines SET debit = 1").execute(ledger.pool()).await.is_err());
        assert!(sqlx::query("DELETE FROM journal_entries").execute(ledger.pool()).await.is_err());
        let closing: i64 = sqlx::query_scalar(
            "SELECT closing FROM period_balances pb JOIN accounts a ON a.id = pb.account_id WHERE a.code='1111' AND period='2026-11'",
        )
        .fetch_one(ledger.pool())
        .await
        .unwrap();
        assert_eq!(closing, 500);
    }

    #[tokio::test]
    async fn non_postable_account_rejected() {
        let ledger = Ledger::new(open_in_memory().await.unwrap());
        let mut d = sale(1, 100);
        d.lines[0].account_code = "11".into();
        assert!(matches!(ledger.post(&d).await, Err(CoreError::AccountNotPostable(_))));
    }
}

//! 應收應付帳款。單據與收付款都透過核心過帳，和傳票在同一筆交易內寫入。

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

use crate::journal::{JournalDraft, JournalLineDraft};
use crate::service::{post_in_tx, Tx};
use crate::{CoreError, CoreResult, Money};

use crate::chart::role_code;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    Receivable,
    Payable,
}

impl DocKind {
    fn as_str(self) -> &'static str {
        match self {
            DocKind::Receivable => "receivable",
            DocKind::Payable => "payable",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            DocKind::Receivable => "AR",
            DocKind::Payable => "AP",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Counterparty {
    #[serde(default)]
    pub id: i64,
    pub code: String,
    pub name: String,
    pub tax_id: Option<String>,
    /// customer / vendor / both
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewDocument {
    pub kind: DocKind,
    pub counterparty_code: String,
    pub doc_date: NaiveDate,
    pub due_date: NaiveDate,
    pub description: String,
    pub invoice_no: Option<String>,
    pub net: Money,
    pub tax: Money,
    /// 對方科目：應收單為收入科目，應付單為費用或存貨科目。
    pub offset_account_code: String,
    #[serde(default = "default_source")]
    pub source: String,
}

fn default_source() -> String {
    "arap".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewSettlement {
    pub doc_no: String,
    pub settle_date: NaiveDate,
    pub amount: Money,
    /// 收付款科目，例如 1111 現金、1113 銀行存款。
    pub cash_account_code: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DocumentView {
    pub id: i64,
    pub doc_no: String,
    pub kind: String,
    pub counterparty_code: String,
    pub counterparty_name: String,
    pub doc_date: String,
    pub due_date: String,
    pub description: String,
    pub invoice_no: Option<String>,
    pub net: Money,
    pub tax: Money,
    pub total: Money,
    pub settled: Money,
    pub open: Money,
    pub entry_no: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct AgingRow {
    pub counterparty_code: String,
    pub counterparty_name: String,
    pub not_due: Money,
    pub d1_30: Money,
    pub d31_60: Money,
    pub d61_90: Money,
    pub over_90: Money,
    pub total: Money,
}

/// 統一編號檢查碼（財政部 2023 年起適用的 5 倍數規則，相容舊的 10 倍數）。
pub fn valid_tax_id(id: &str) -> bool {
    if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let w = [1, 2, 1, 2, 1, 2, 4, 1];
    let d: Vec<u32> = id.bytes().map(|b| (b - b'0') as u32).collect();
    let sum: u32 = d.iter().zip(w).map(|(x, w)| { let p = x * w; p / 10 + p % 10 }).sum();
    sum % 5 == 0 || (d[6] == 7 && (sum + 1) % 5 == 0)
}

#[derive(Clone)]
pub struct ArAp {
    pool: SqlitePool,
}

impl ArAp {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn counterparties(&self) -> CoreResult<Vec<Counterparty>> {
        Ok(sqlx::query_as::<_, Counterparty>("SELECT id, code, name, tax_id, kind FROM counterparties ORDER BY code")
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn create_counterparty(&self, c: &Counterparty) -> CoreResult<Counterparty> {
        if c.code.trim().is_empty() || c.name.trim().is_empty() {
            return Err(CoreError::Invalid("代碼與名稱必填".into()));
        }
        if let Some(t) = c.tax_id.as_deref().filter(|t| !t.is_empty()) {
            if !valid_tax_id(t) {
                return Err(CoreError::Invalid(format!("統一編號 {t} 格式或檢查碼不正確")));
            }
        }
        if !matches!(c.kind.as_str(), "customer" | "vendor" | "both") {
            return Err(CoreError::Invalid("類別必須是 customer、vendor 或 both".into()));
        }
        let id: i64 = sqlx::query_scalar("INSERT INTO counterparties (code, name, tax_id, kind) VALUES (?, ?, ?, ?) RETURNING id")
            .bind(c.code.trim())
            .bind(c.name.trim())
            .bind(c.tax_id.as_deref().filter(|s| !s.is_empty()))
            .bind(&c.kind)
            .fetch_one(&self.pool)
            .await?;
        Ok(Counterparty { id, ..c.clone() })
    }

    /// 開立應收或應付單，並在同一交易內過帳。
    pub async fn create_document(&self, d: &NewDocument) -> CoreResult<DocumentView> {
        let mut tx = self.pool.begin().await?;
        let doc_no = create_document_in_tx(&mut tx, d).await?;
        tx.commit().await?;
        self.document(&doc_no).await
    }

    /// 收款（應收）或付款（應付），沖銷單據未結餘額。
    pub async fn settle(&self, s: &NewSettlement) -> CoreResult<DocumentView> {
        if s.amount.0 <= 0 {
            return Err(CoreError::Invalid("金額必須大於零".into()));
        }
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            "SELECT d.id, d.kind, d.total, d.doc_date, c.name,
                    COALESCE((SELECT SUM(amount) FROM ar_ap_settlements WHERE document_id = d.id), 0) AS settled
             FROM ar_ap_documents d JOIN counterparties c ON c.id = d.counterparty_id WHERE d.doc_no = ?",
        )
        .bind(&s.doc_no)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| CoreError::DocumentNotFound(s.doc_no.clone()))?;
        let doc_id: i64 = row.get("id");
        let kind: String = row.get("kind");
        let total: i64 = row.get("total");
        let settled: i64 = row.get("settled");
        let doc_date: String = row.get("doc_date");
        let name: String = row.get("name");
        let open = total - settled;
        if s.amount.0 > open {
            return Err(CoreError::OverSettlement { amount: s.amount.0, open });
        }
        if s.settle_date.to_string() < doc_date {
            return Err(CoreError::Invalid("收付款日期不能早於單據日期".into()));
        }

        let cash_id: i64 = sqlx::query_scalar("SELECT id FROM accounts WHERE code = ?")
            .bind(&s.cash_account_code)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| CoreError::AccountNotFound(s.cash_account_code.clone()))?;

        let ar = role_code(&mut *tx, "ar").await?;
        let ap = role_code(&mut *tx, "ap").await?;
        let l = |code: &str, debit: Money, credit: Money| JournalLineDraft {
            account_code: code.into(),
            debit,
            credit,
            memo: Some(s.doc_no.clone()),
            dimensions: Default::default(),
        };
        let (lines, label) = if kind == "receivable" {
            (vec![l(&s.cash_account_code, s.amount, Money::ZERO), l(&ar, Money::ZERO, s.amount)], "收款")
        } else {
            (vec![l(&ap, s.amount, Money::ZERO), l(&s.cash_account_code, Money::ZERO, s.amount)], "付款")
        };
        let draft = JournalDraft::new(s.settle_date, format!("{name} {label} {}", s.doc_no), "arap:settlement", lines);
        let posted = post_in_tx(&mut tx, &draft).await?;
        sqlx::query("INSERT INTO ar_ap_settlements (document_id, settle_date, amount, account_id, entry_id) VALUES (?, ?, ?, ?, ?)")
            .bind(doc_id)
            .bind(s.settle_date.to_string())
            .bind(s.amount)
            .bind(cash_id)
            .bind(posted.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.document(&s.doc_no).await
    }

    const VIEW_SQL: &'static str = "SELECT d.id, d.doc_no, d.kind, c.code AS counterparty_code, c.name AS counterparty_name,
            d.doc_date, d.due_date, d.description, d.invoice_no, d.net, d.tax, d.total,
            COALESCE(s.amt, 0) AS settled, d.total - COALESCE(s.amt, 0) AS open, e.entry_no
         FROM ar_ap_documents d
         JOIN counterparties c ON c.id = d.counterparty_id
         JOIN journal_entries e ON e.id = d.entry_id
         LEFT JOIN (SELECT document_id, SUM(amount) AS amt FROM ar_ap_settlements GROUP BY document_id) s
                ON s.document_id = d.id";

    pub async fn document(&self, doc_no: &str) -> CoreResult<DocumentView> {
        sqlx::query_as::<_, DocumentView>(&format!("{} WHERE d.doc_no = ?", Self::VIEW_SQL))
            .bind(doc_no)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| CoreError::DocumentNotFound(doc_no.into()))
    }

    pub async fn documents(&self, kind: DocKind, open_only: bool) -> CoreResult<Vec<DocumentView>> {
        let filter = if open_only { " AND d.total - COALESCE(s.amt, 0) > 0" } else { "" };
        Ok(sqlx::query_as::<_, DocumentView>(&format!(
            "{} WHERE d.kind = ?{filter} ORDER BY d.doc_date DESC, d.id DESC",
            Self::VIEW_SQL
        ))
        .bind(kind.as_str())
        .fetch_all(&self.pool)
        .await?)
    }

    /// 帳齡分析：以到期日計算逾期天數，只看截至 as_of 的單據與收付款。
    pub async fn aging(&self, kind: DocKind, as_of: NaiveDate) -> CoreResult<Vec<AgingRow>> {
        let rows = sqlx::query(
            "SELECT c.code, c.name, d.due_date,
                    d.total - COALESCE((SELECT SUM(amount) FROM ar_ap_settlements
                                        WHERE document_id = d.id AND settle_date <= ?1), 0) AS open
             FROM ar_ap_documents d JOIN counterparties c ON c.id = d.counterparty_id
             WHERE d.kind = ?2 AND d.doc_date <= ?1
             ORDER BY c.code",
        )
        .bind(as_of.to_string())
        .bind(kind.as_str())
        .fetch_all(&self.pool)
        .await?;

        let mut out: Vec<AgingRow> = Vec::new();
        for r in rows {
            let open = Money(r.get::<i64, _>("open"));
            if open.0 <= 0 {
                continue;
            }
            let code: String = r.get("code");
            let due: String = r.get("due_date");
            let due = NaiveDate::parse_from_str(&due, "%Y-%m-%d").map_err(|e| CoreError::Invalid(e.to_string()))?;
            let days = (as_of - due).num_days();
            if out.last().map(|a| a.counterparty_code != code).unwrap_or(true) {
                out.push(AgingRow { counterparty_code: code, counterparty_name: r.get("name"), ..Default::default() });
            }
            let row = out.last_mut().unwrap();
            let bucket = match days {
                d if d <= 0 => &mut row.not_due,
                1..=30 => &mut row.d1_30,
                31..=60 => &mut row.d31_60,
                61..=90 => &mut row.d61_90,
                _ => &mut row.over_90,
            };
            *bucket = *bucket + open;
            row.total = row.total + open;
        }
        Ok(out)
    }
}

/// 在呼叫端交易內開立應收或應付單並過帳，回傳單號。產業模組（例如賒銷）使用。
pub async fn create_document_in_tx(tx: &mut Tx<'_>, d: &NewDocument) -> CoreResult<String> {
    // 期初帳款記在開帳基準日，但保留原始到期日（可能早於基準日）
    if d.due_date < d.doc_date && !d.source.starts_with("opening:") {
        return Err(CoreError::Invalid("到期日不能早於單據日期".into()));
    }
    if d.net.0 <= 0 || d.tax.0 < 0 {
        return Err(CoreError::Invalid("未稅金額必須大於零".into()));
    }
        let total = d.net + d.tax;
        let cp_id: i64 = sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ?")
            .bind(&d.counterparty_code)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| CoreError::CounterpartyNotFound(d.counterparty_code.clone()))?;
        let cp_name: String = sqlx::query_scalar("SELECT name FROM counterparties WHERE id = ?")
            .bind(cp_id)
            .fetch_one(&mut **tx)
            .await?;

        let ym = d.doc_date.format("%Y%m").to_string();
        let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM ar_ap_documents WHERE kind = ? AND substr(doc_date, 1, 7) = ?")
            .bind(d.kind.as_str())
            .bind(d.doc_date.format("%Y-%m").to_string())
            .fetch_one(&mut **tx)
            .await?;
        let doc_no = format!("{}-{}-{:04}", d.kind.prefix(), ym, seq);

        let ar = role_code(&mut **tx, "ar").await?;
        let ap = role_code(&mut **tx, "ap").await?;
        let output_tax = role_code(&mut **tx, "output_tax").await?;
        let input_tax = role_code(&mut **tx, "input_tax").await?;
        let l = |code: &str, debit: Money, credit: Money| JournalLineDraft {
            account_code: code.into(),
            debit,
            credit,
            memo: Some(doc_no.clone()),
            dimensions: Default::default(),
        };
        let mut lines = Vec::new();
        match d.kind {
            DocKind::Receivable => {
                lines.push(l(&ar, total, Money::ZERO));
                lines.push(l(&d.offset_account_code, Money::ZERO, d.net));
                if d.tax.0 > 0 {
                    lines.push(l(&output_tax, Money::ZERO, d.tax));
                }
            }
            DocKind::Payable => {
                lines.push(l(&d.offset_account_code, d.net, Money::ZERO));
                if d.tax.0 > 0 {
                    lines.push(l(&input_tax, d.tax, Money::ZERO));
                }
                lines.push(l(&ap, Money::ZERO, total));
            }
        }
        let draft = JournalDraft::new(d.doc_date, format!("{} {}", cp_name, d.description), d.source.clone(), lines);
        let posted = post_in_tx(tx, &draft).await?;

        sqlx::query(
            "INSERT INTO ar_ap_documents
               (doc_no, kind, counterparty_id, doc_date, due_date, description, invoice_no, net, tax, total, entry_id, source)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&doc_no)
        .bind(d.kind.as_str())
        .bind(cp_id)
        .bind(d.doc_date.to_string())
        .bind(d.due_date.to_string())
        .bind(&d.description)
        .bind(d.invoice_no.as_deref().filter(|s| !s.is_empty()))
        .bind(d.net)
        .bind(d.tax)
        .bind(total)
        .bind(posted.id)
        .bind(&d.source)
        .execute(&mut **tx)
        .await?;
    Ok(doc_no)
}

/// 以折讓或退回沖減應收應付單（例如銷貨退回）。呼叫端先過帳一張貸記應收（或借記應付）的傳票，
/// 這裡檢查未沖餘額並記錄沖帳。
pub async fn credit_note_in_tx(tx: &mut Tx<'_>, doc_no: &str, date: NaiveDate, amount: Money, entry_id: i64) -> CoreResult<()> {
    let row = sqlx::query(
        "SELECT d.id, d.kind, d.total, d.doc_date,
                COALESCE((SELECT SUM(amount) FROM ar_ap_settlements WHERE document_id = d.id), 0) AS settled
         FROM ar_ap_documents d WHERE d.doc_no = ?",
    )
    .bind(doc_no)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| CoreError::DocumentNotFound(doc_no.into()))?;
    let open = row.get::<i64, _>("total") - row.get::<i64, _>("settled");
    if amount.0 <= 0 || amount.0 > open {
        return Err(CoreError::OverSettlement { amount: amount.0, open });
    }
    let role = if row.get::<String, _>("kind") == "receivable" { "ar" } else { "ap" };
    let code = role_code(&mut **tx, role).await?;
    sqlx::query(
        "INSERT INTO ar_ap_settlements (document_id, settle_date, amount, account_id, entry_id, kind)
         SELECT ?, ?, ?, id, ?, 'credit_note' FROM accounts WHERE code = ?",
    )
    .bind(row.get::<i64, _>("id"))
    .bind(date.to_string())
    .bind(amount)
    .bind(entry_id)
    .bind(&code)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::service::Ledger;

    fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    async fn setup() -> (ArAp, Ledger) {
        let pool = open_in_memory().await.unwrap();
        crate::chart::ensure_initialized(&pool).await.unwrap();
        let arap = ArAp::new(pool.clone());
        for (code, name, kind) in [("C001", "大安商行", "customer"), ("V001", "信義批發", "vendor")] {
            arap.create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: None, kind: kind.into() })
                .await
                .unwrap();
        }
        (arap, Ledger::new(pool))
    }

    fn doc(kind: DocKind, cp: &str, d: &str, due: &str, net: i64, offset: &str) -> NewDocument {
        NewDocument {
            kind,
            counterparty_code: cp.into(),
            doc_date: date(d),
            due_date: date(due),
            description: "test".into(),
            invoice_no: None,
            net: Money(net),
            tax: Money(net / 20),
            offset_account_code: offset.into(),
            source: "arap".into(),
        }
    }

    #[tokio::test]
    async fn receivable_settle_and_aging() {
        let (arap, ledger) = setup().await;
        let d = arap.create_document(&doc(DocKind::Receivable, "C001", "2026-10-01", "2026-10-31", 100_000, "4101")).await.unwrap();
        assert_eq!(d.doc_no, "AR-202610-0001");
        assert_eq!(d.total, Money(105_000));
        let d = arap
            .settle(&NewSettlement { doc_no: d.doc_no.clone(), settle_date: date("2026-11-05"), amount: Money(5_000), cash_account_code: "1103".into() })
            .await
            .unwrap();
        assert_eq!(d.open, Money(100_000));
        // 超額沖帳被擋
        assert!(matches!(
            arap.settle(&NewSettlement { doc_no: d.doc_no.clone(), settle_date: date("2026-11-06"), amount: Money(100_001), cash_account_code: "1103".into() }).await,
            Err(CoreError::OverSettlement { .. })
        ));
        let aging = arap.aging(DocKind::Receivable, date("2026-12-15")).await.unwrap();
        assert_eq!(aging[0].d31_60, Money(100_000));
        // 應收帳款科目餘額與未沖餘額一致
        let tb = ledger.trial_balance("2026-12").await.unwrap();
        let ar = tb.iter().find(|r| r.code == "1171").unwrap();
        assert_eq!(ar.debit.0 - ar.credit.0, 100_000);
    }

    #[tokio::test]
    async fn payable_posts_input_tax() {
        let (arap, ledger) = setup().await;
        arap.create_document(&doc(DocKind::Payable, "V001", "2026-12-01", "2026-12-31", 40_000, "1301")).await.unwrap();
        let tb = ledger.trial_balance("2026-12").await.unwrap();
        let get = |c: &str| tb.iter().find(|r| r.code == c).unwrap().clone();
        assert_eq!(get("1414").debit, Money(2_000));
        assert_eq!(get("2171").credit, Money(42_000));
    }

    #[tokio::test]
    async fn closed_period_blocks_document() {
        let (arap, ledger) = setup().await;
        ledger.close_period("2026-10").await.unwrap();
        assert!(matches!(
            arap.create_document(&doc(DocKind::Receivable, "C001", "2026-10-15", "2026-11-15", 1_000, "4101")).await,
            Err(CoreError::PeriodClosed(_))
        ));
    }
}

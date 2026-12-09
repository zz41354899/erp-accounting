//! 新公司開帳：在「開帳基準日」（通常是上一年度最後一天）把舊帳的期末餘額搬進來。
//!
//! 有明細帳的科目（應收、應付，以及產業模組的庫存）要逐筆輸入明細，
//! 明細過帳時對方科目一律記「開帳過渡」科目；最後輸入整張期初試算表，
//! 有明細的科目只核對金額，其餘科目和開帳過渡科目一起寫成一張開帳傳票。
//! 完成後開帳過渡科目必須是零，開帳就鎖定，不能再新增期初資料。

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::arap::{self, DocKind, NewDocument};
use crate::chart::{self, NewAccount};
use crate::error::{CoreError, CoreResult};
use crate::journal::{JournalDraft, JournalLineDraft};
use crate::money::Money;
use crate::service::{post_in_tx, Tx};
use crate::settings;

pub const CLEARING_ROLE: &str = "opening_clearing";
pub const CLEARING_CODE: &str = "3900";
/// 期初明細傳票的來源前綴，例如 opening:arap、opening:stock
pub const SOURCE_PREFIX: &str = "opening:";
pub const BALANCE_SOURCE: &str = "opening:balance";

#[derive(Debug, Clone, Serialize)]
pub struct OpeningStatus {
    pub cutoff: Option<NaiveDate>,
    pub done: bool,
    pub clearing_code: Option<String>,
    /// 開帳過渡科目目前餘額（借方為正）
    pub clearing_balance: i64,
    /// 基準日之後已經有的一般傳票數
    pub later_entries: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewOpenItem {
    /// receivable 或 payable
    pub kind: String,
    pub counterparty_code: String,
    pub invoice_no: Option<String>,
    /// 原始單據日期（只做紀錄）
    pub invoice_date: Option<NaiveDate>,
    pub due_date: Option<NaiveDate>,
    /// 未收（未付）金額，含稅
    pub amount: i64,
    #[serde(default)]
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OpenItem {
    pub doc_no: String,
    pub kind: String,
    pub counterparty_code: String,
    pub counterparty_name: String,
    pub invoice_no: Option<String>,
    pub due_date: String,
    pub description: String,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BalanceRow {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub normal_side: String,
    /// 有明細帳：金額由明細決定，試算表只核對
    pub controlled: bool,
    /// 明細已過帳的金額（借方為正）
    pub detail_balance: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningBalance {
    pub account_code: String,
    #[serde(default)]
    pub debit: i64,
    #[serde(default)]
    pub credit: i64,
}

pub async fn cutoff(pool: &SqlitePool) -> CoreResult<Option<NaiveDate>> {
    Ok(settings::get(pool, "opening_cutoff").await?.and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok()))
}

pub async fn is_done(pool: &SqlitePool) -> CoreResult<bool> {
    Ok(settings::get(pool, "opening_done").await?.is_some_and(|s| !s.is_empty()))
}

async fn detail_count(pool: &SqlitePool) -> CoreResult<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE status = 'posted' AND source LIKE 'opening:%'")
        .fetch_one(pool)
        .await?)
}

pub async fn status(pool: &SqlitePool) -> CoreResult<OpeningStatus> {
    let cutoff = cutoff(pool).await?;
    let clearing_code = chart::role_code(pool, CLEARING_ROLE).await.ok();
    let clearing_balance = match &clearing_code {
        Some(c) => balance(pool, c).await?,
        None => 0,
    };
    let later_entries: i64 = match cutoff {
        Some(d) => sqlx::query_scalar(
            "SELECT COUNT(*) FROM journal_entries WHERE status = 'posted' AND source NOT LIKE 'opening:%' AND entry_date > ?",
        )
        .bind(d.to_string())
        .fetch_one(pool)
        .await?,
        None => 0,
    };
    Ok(OpeningStatus { cutoff, done: is_done(pool).await?, clearing_code, clearing_balance, later_entries })
}

async fn balance(pool: &SqlitePool, code: &str) -> CoreResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ?",
    )
    .bind(code)
    .fetch_one(pool)
    .await?)
}

/// 設定開帳基準日。已有期初明細或已完成開帳就不能再改。
pub async fn set_cutoff(pool: &SqlitePool, date: NaiveDate) -> CoreResult<()> {
    if is_done(pool).await? {
        return Err(CoreError::Invalid("已完成開帳，不能再修改基準日".into()));
    }
    if detail_count(pool).await? > 0 {
        return Err(CoreError::Invalid("已經輸入期初明細，不能再修改基準日".into()));
    }
    settings::set(pool, "opening_cutoff", &date.to_string()).await?;
    ensure_clearing(pool).await?;
    Ok(())
}

/// 確保有「開帳過渡」科目並設定角色。
pub async fn ensure_clearing(pool: &SqlitePool) -> CoreResult<String> {
    if let Ok(code) = chart::role_code(pool, CLEARING_ROLE).await {
        return Ok(code);
    }
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM accounts WHERE code = ?").bind(CLEARING_CODE).fetch_optional(pool).await?;
    if exists.is_none() {
        let parent: Option<String> = sqlx::query_scalar("SELECT code FROM accounts WHERE code = '3' AND kind = 'equity'").fetch_optional(pool).await?;
        chart::create_account(
            pool,
            &NewAccount {
                code: CLEARING_CODE.into(),
                name: "開帳過渡（完成開帳後應為零）".into(),
                kind: Some("equity".into()),
                parent_code: parent,
                normal_side: None,
                extra: serde_json::json!({}),
            },
        )
        .await?;
    }
    chart::set_role(pool, CLEARING_ROLE, CLEARING_CODE).await?;
    Ok(CLEARING_CODE.into())
}

/// 給產業模組用：在交易內確認還可以輸入期初資料，回傳（基準日、開帳過渡科目）。
pub async fn begin_detail(tx: &mut Tx<'_>) -> CoreResult<(NaiveDate, String)> {
    let done: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'opening_done'").fetch_optional(&mut **tx).await?;
    if done.is_some_and(|s| !s.is_empty()) {
        return Err(CoreError::Invalid("已完成開帳，不能再新增期初資料".into()));
    }
    let cutoff: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'opening_cutoff'").fetch_optional(&mut **tx).await?;
    let cutoff = cutoff
        .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
        .ok_or_else(|| CoreError::Invalid("請先設定開帳基準日".into()))?;
    let clearing = chart::role_code(&mut **tx, CLEARING_ROLE).await?;
    Ok((cutoff, clearing))
}

/// 新增一筆期初未收（未付）帳款。記在基準日，對方科目為開帳過渡；之後可以正常收付款沖帳。
pub async fn add_item(pool: &SqlitePool, item: &NewOpenItem) -> CoreResult<String> {
    if item.amount <= 0 {
        return Err(CoreError::Invalid("金額必須大於零".into()));
    }
    let kind = match item.kind.as_str() {
        "receivable" => DocKind::Receivable,
        "payable" => DocKind::Payable,
        _ => return Err(CoreError::Invalid("類別必須是 receivable 或 payable".into())),
    };
    let mut tx = pool.begin().await?;
    let (cutoff, clearing) = begin_detail(&mut tx).await?;
    // 到期日早於基準日的帳款，在系統裡視為基準日到期（帳齡從基準日起算）
    let due = item.due_date.unwrap_or(cutoff.checked_add_days(Days::new(30)).unwrap()).max(cutoff);
    let mut desc = String::from(if kind == DocKind::Receivable { "期初應收" } else { "期初應付" });
    if let Some(d) = item.invoice_date {
        desc.push_str(&format!("（原單據日 {d}）"));
    }
    if !item.memo.trim().is_empty() {
        desc.push(' ');
        desc.push_str(item.memo.trim());
    }
    let no = arap::create_document_in_tx(
        &mut tx,
        &NewDocument {
            kind,
            counterparty_code: item.counterparty_code.trim().into(),
            doc_date: cutoff,
            due_date: due,
            description: desc,
            invoice_no: item.invoice_no.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty()),
            net: Money(item.amount),
            tax: Money::ZERO,
            offset_account_code: clearing,
            source: "opening:arap".into(),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(no)
}

pub async fn items(pool: &SqlitePool) -> CoreResult<Vec<OpenItem>> {
    Ok(sqlx::query_as(
        "SELECT d.doc_no, d.kind, c.code AS counterparty_code, c.name AS counterparty_name, d.invoice_no, d.due_date, d.description, d.total
         FROM ar_ap_documents d JOIN counterparties c ON c.id = d.counterparty_id
         WHERE d.source = 'opening:arap' ORDER BY d.kind DESC, c.code, d.id",
    )
    .fetch_all(pool)
    .await?)
}

async fn controlled(pool: &SqlitePool, clearing: &str) -> CoreResult<BTreeMap<String, i64>> {
    let mut codes = BTreeSet::new();
    for role in ["ar", "ap"] {
        if let Ok(c) = chart::role_code(pool, role).await {
            codes.insert(c);
        }
    }
    let with_detail: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT a.code FROM posted_lines l JOIN accounts a ON a.id = l.account_id
         WHERE l.source LIKE 'opening:%' AND l.source <> ?",
    )
    .bind(BALANCE_SOURCE)
    .fetch_all(pool)
    .await?;
    codes.extend(with_detail);
    codes.remove(clearing);
    let mut out = BTreeMap::new();
    for c in codes {
        let b: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id
             WHERE a.code = ? AND l.source LIKE 'opening:%'",
        )
        .bind(&c)
        .fetch_one(pool)
        .await?;
        out.insert(c, b);
    }
    Ok(out)
}

/// 期初試算表要填的科目：資產、負債、權益類的明細科目（不含開帳過渡）。
pub async fn balance_rows(pool: &SqlitePool) -> CoreResult<Vec<BalanceRow>> {
    let clearing = ensure_clearing(pool).await?;
    let ctl = controlled(pool, &clearing).await?;
    let accounts = chart::accounts(pool, false).await?;
    Ok(accounts
        .into_iter()
        .filter(|a| a.is_postable && matches!(a.kind.as_str(), "asset" | "liability" | "equity") && a.code != clearing)
        .map(|a| BalanceRow {
            controlled: ctl.contains_key(&a.code),
            detail_balance: ctl.get(&a.code).copied().unwrap_or(0),
            code: a.code,
            name: a.name,
            kind: a.kind,
            normal_side: a.normal_side,
        })
        .collect())
}

/// 完成開帳：核對期初試算表，寫入開帳傳票，鎖定開帳。
pub async fn finalize(pool: &SqlitePool, lines: &[OpeningBalance]) -> CoreResult<Option<String>> {
    if is_done(pool).await? {
        return Err(CoreError::Invalid("已經完成開帳".into()));
    }
    let cutoff = cutoff(pool).await?.ok_or_else(|| CoreError::Invalid("請先設定開帳基準日".into()))?;
    let clearing = ensure_clearing(pool).await?;
    let ctl = controlled(pool, &clearing).await?;
    let accounts: BTreeMap<String, chart::Account> = chart::accounts(pool, true).await?.into_iter().map(|a| (a.code.clone(), a)).collect();

    let mut nets: BTreeMap<String, i64> = BTreeMap::new();
    for l in lines {
        if l.debit < 0 || l.credit < 0 {
            return Err(CoreError::Invalid(format!("科目 {} 金額不能為負", l.account_code)));
        }
        let code = l.account_code.trim();
        let a = accounts.get(code).ok_or_else(|| CoreError::AccountNotFound(code.into()))?;
        if !a.is_postable {
            return Err(CoreError::AccountNotPostable(code.into()));
        }
        if !matches!(a.kind.as_str(), "asset" | "liability" | "equity") {
            return Err(CoreError::Invalid(format!("{code} {} 是損益科目，期初只輸入資產、負債、權益科目（損益請先結轉到累積盈虧）", a.name)));
        }
        if code == clearing {
            return Err(CoreError::Invalid("開帳過渡科目由系統計算，不用輸入".into()));
        }
        *nets.entry(code.to_string()).or_default() += l.debit - l.credit;
    }

    let (debit, credit) = nets.values().fold((0, 0), |(d, c), &n| if n > 0 { (d + n, c) } else { (d, c - n) });
    if debit != credit {
        return Err(CoreError::Unbalanced { debit, credit });
    }
    // 有明細帳的科目，試算表金額必須等於明細合計
    for (code, &detail) in &ctl {
        let entered = nets.get(code).copied().unwrap_or(0);
        if entered != detail {
            let name = accounts.get(code).map(|a| a.name.as_str()).unwrap_or("");
            return Err(CoreError::Invalid(format!(
                "{code} {name}：試算表金額 {} 與逐筆明細合計 {} 不一致，請補齊明細或修正金額",
                Money(entered.abs()),
                Money(detail.abs())
            )));
        }
    }

    let mut draft_lines = Vec::new();
    let mut clearing_net = 0;
    for (code, &n) in &nets {
        if n == 0 {
            continue;
        }
        if ctl.contains_key(code) {
            clearing_net += n;
            continue;
        }
        draft_lines.push(if n > 0 { JournalLineDraft::debit(code, Money(n)) } else { JournalLineDraft::credit(code, Money(-n)) });
    }
    if clearing_net != 0 {
        draft_lines.push(if clearing_net > 0 {
            JournalLineDraft::debit(&clearing, Money(clearing_net))
        } else {
            JournalLineDraft::credit(&clearing, Money(-clearing_net))
        });
    }

    let mut tx = pool.begin().await?;
    let entry_no = if draft_lines.len() >= 2 {
        let posted = post_in_tx(&mut tx, &JournalDraft::new(cutoff, "期初開帳", BALANCE_SOURCE, draft_lines)).await?;
        Some(posted.entry_no)
    } else {
        None
    };
    let left: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ?",
    )
    .bind(&clearing)
    .fetch_one(&mut *tx)
    .await?;
    if left != 0 {
        return Err(CoreError::Invalid(format!("開帳過渡科目還有餘額 {}，請檢查明細與試算表", Money(left))));
    }
    sqlx::query("INSERT INTO settings (key, value) VALUES ('opening_done', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO audit_log (action, entity, detail) VALUES ('opening.finalize', 'opening', json_object('cutoff', ?, 'entry_no', ?))")
        .bind(cutoff.to_string())
        .bind(&entry_no)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(entry_no)
}

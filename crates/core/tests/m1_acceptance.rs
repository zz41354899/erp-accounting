//! M1 通過條件：
//! 1. 不平衡傳票寫不進去（服務層與直接下 SQL 都一樣）
//! 2. 已過帳傳票改不了（包含直接下 SQL）
//! 3. 沖銷後餘額歸零

use chrono::NaiveDate;
use erp_core::custom_fields::{self, FieldDef};
use erp_core::db::open_in_memory;
use erp_core::journal::{JournalDraft, JournalLineDraft as L};
use erp_core::service::{EntryFilter, Ledger};
use erp_core::{chart, dimensions, CoreError, Money};
use sqlx::SqlitePool;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn sale(date: &str, amount: i64) -> JournalDraft {
    JournalDraft::new(d(date), "現金銷貨", "manual", vec![L::debit("1101", Money(amount)), L::credit("4101", Money(amount))])
}

async fn ledger() -> Ledger {
    Ledger::new(open_in_memory().await.unwrap())
}

async fn sql(pool: &SqlitePool, q: &str) -> Result<(), sqlx::Error> {
    sqlx::query(q).execute(pool).await.map(|_| ())
}

async fn balance(l: &Ledger, period: &str) -> Vec<(String, i64)> {
    l.trial_balance(period).await.unwrap().into_iter().map(|r| (r.code, r.debit.0 - r.credit.0)).collect()
}

// ---------- 科目範本 ----------

#[tokio::test]
async fn taiwan_template_loaded_with_roles() {
    let l = ledger().await;
    let accounts = chart::accounts(l.pool(), false).await.unwrap();
    assert!(accounts.len() >= 150);
    let parent = accounts.iter().find(|a| a.code == "1100").unwrap();
    assert!(!parent.is_postable, "有子科目的科目應為彙總科目");
    let contra = accounts.iter().find(|a| a.code == "1612").unwrap();
    assert_eq!(contra.normal_side, "credit", "累計折舊為貸方科目");
    let roles = chart::roles(l.pool()).await.unwrap();
    assert_eq!(roles["ar"], "1171");
    assert_eq!(roles["current_year_profit"], "3353");
}

#[tokio::test]
async fn cannot_post_to_summary_account() {
    let l = ledger().await;
    let mut draft = sale("2026-01-05", 100);
    draft.lines[0].account_code = "1100".into();
    assert!(matches!(l.post(&draft).await, Err(CoreError::AccountNotPostable(_))));
}

#[tokio::test]
async fn new_child_account_turns_parent_into_summary() {
    let l = ledger().await;
    chart::create_account(
        l.pool(),
        &chart::NewAccount { code: "110301".into(), name: "台銀活存".into(), kind: None, parent_code: Some("1103".into()), normal_side: None, extra: serde_json::json!({}) },
    )
    .await
    .unwrap();
    let accounts = chart::accounts(l.pool(), false).await.unwrap();
    assert!(!accounts.iter().find(|a| a.code == "1103").unwrap().is_postable);
    // 已有分錄的科目不能再新增子科目
    l.post(&sale("2026-01-05", 100)).await.unwrap();
    let err = chart::create_account(
        l.pool(),
        &chart::NewAccount { code: "110101".into(), name: "x".into(), kind: None, parent_code: Some("1101".into()), normal_side: None, extra: serde_json::json!({}) },
    )
    .await;
    assert!(err.is_err());
}

// ---------- 條件 1：不平衡寫不進去 ----------

#[tokio::test]
async fn unbalanced_rejected_by_service() {
    let l = ledger().await;
    let draft = JournalDraft::new(d("2026-01-05"), "x", "manual", vec![L::debit("1101", Money(100)), L::credit("4101", Money(99))]);
    assert!(matches!(l.post(&draft).await, Err(CoreError::Unbalanced { .. })));
    // 草稿可以存，但不能過帳
    let id = l.save_draft(&draft).await.unwrap();
    assert!(matches!(l.post_draft(id).await, Err(CoreError::Unbalanced { .. })));
    assert!(l.trial_balance("2026-12").await.unwrap().is_empty(), "草稿不能出現在報表");
}

#[tokio::test]
async fn unbalanced_rejected_by_database() {
    let l = ledger().await;
    let p = l.pool();
    sql(p, "INSERT INTO periods (period) VALUES ('2026-01')").await.unwrap();
    // 直接插入已過帳狀態：擋
    assert!(sql(p, "INSERT INTO journal_entries (status, entry_no, entry_date, period, description, posted_at) VALUES ('posted', 'X1', '2026-01-05', '2026-01', 'hack', 'now')").await.is_err());
    // 插入不平衡草稿再改成已過帳：擋
    sql(p, "INSERT INTO journal_entries (id, entry_date, period, description) VALUES (900, '2026-01-05', '2026-01', 'hack')").await.unwrap();
    sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id, debit) SELECT 900, 1, id, 100 FROM accounts WHERE code = '1101'").await.unwrap();
    sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id, credit) SELECT 900, 2, id, 50 FROM accounts WHERE code = '4101'").await.unwrap();
    let err = sql(p, "UPDATE journal_entries SET status = 'posted', entry_no = 'X2', posted_at = 'now' WHERE id = 900").await;
    assert!(err.unwrap_err().to_string().contains("not balanced"));
    // 單邊一行也擋
    sql(p, "INSERT INTO journal_entries (id, entry_date, period, description) VALUES (901, '2026-01-05', '2026-01', 'hack')").await.unwrap();
    sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id, debit) SELECT 901, 1, id, 100 FROM accounts WHERE code = '1101'").await.unwrap();
    assert!(sql(p, "UPDATE journal_entries SET status = 'posted', entry_no = 'X3', posted_at = 'now' WHERE id = 901").await.is_err());
    // 同一行借貸都有值、或金額為零：擋
    assert!(sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id, debit, credit) SELECT 901, 2, id, 10, 10 FROM accounts WHERE code = '4101'").await.is_err());
    assert!(sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id) SELECT 901, 3, id FROM accounts WHERE code = '4101'").await.is_err());
    // 記到彙總科目：擋
    assert!(sql(p, "INSERT INTO journal_lines (entry_id, line_no, account_id, credit) SELECT 901, 4, id, 100 FROM accounts WHERE code = '4100'").await.is_err());
    assert!(l.trial_balance("2026-12").await.unwrap().is_empty());
}

// ---------- 條件 2：已過帳改不了 ----------

#[tokio::test]
async fn posted_entry_immutable_even_with_raw_sql() {
    let l = ledger().await;
    let p = l.pool();
    dimensions::create_type(p, "dept", "部門").await.unwrap();
    dimensions::create_value(p, "dept", "SALES", "業務部").await.unwrap();
    let mut draft = sale("2026-01-05", 1000);
    draft.lines[1] = draft.lines[1].clone().dim("dept", "SALES");
    let e = l.post(&draft).await.unwrap();
    let id = e.id;

    let attacks = [
        format!("UPDATE journal_entries SET description = 'changed' WHERE id = {id}"),
        format!("UPDATE journal_entries SET entry_date = '2026-01-06' WHERE id = {id}"),
        format!("UPDATE journal_entries SET status = 'draft', entry_no = NULL, posted_at = NULL WHERE id = {id}"),
        format!("DELETE FROM journal_entries WHERE id = {id}"),
        format!("UPDATE journal_lines SET debit = 1 WHERE entry_id = {id}"),
        format!("UPDATE journal_lines SET account_id = account_id WHERE entry_id = {id}"),
        format!("DELETE FROM journal_lines WHERE entry_id = {id}"),
        format!("INSERT INTO journal_lines (entry_id, line_no, account_id, debit) SELECT {id}, 9, id, 5 FROM accounts WHERE code = '1101'"),
        format!("DELETE FROM journal_line_dimensions WHERE line_id IN (SELECT id FROM journal_lines WHERE entry_id = {id})"),
        format!("UPDATE journal_line_dimensions SET value_id = value_id"),
        "DELETE FROM audit_log".to_string(),
        "UPDATE audit_log SET action = 'x'".to_string(),
        "UPDATE accounts SET code = '9999' WHERE code = '1101'".to_string(),
        "UPDATE accounts SET is_postable = 0 WHERE code = '1101'".to_string(),
        "DELETE FROM accounts WHERE code = '1101'".to_string(),
    ];
    for q in &attacks {
        assert!(sql(p, q).await.is_err(), "應該被擋下：{q}");
    }
    // 服務層也擋
    assert!(matches!(l.update_draft(id, &sale("2026-01-05", 1)).await, Err(CoreError::EntryPosted(_))));
    assert!(matches!(l.delete_draft(id).await, Err(CoreError::EntryPosted(_))));
    // 資料原封不動
    let detail = l.entry(id).await.unwrap();
    assert_eq!(detail.summary.description, "現金銷貨");
    assert_eq!(detail.lines.len(), 2);
    assert_eq!(detail.lines[1].dimensions["dept"], "SALES");
}

#[tokio::test]
async fn closed_period_fully_locked() {
    let l = ledger().await;
    let p = l.pool();
    l.post(&sale("2026-01-05", 500)).await.unwrap();
    let draft_id = l.save_draft(&sale("2026-02-01", 1)).await.unwrap();
    l.close_period("2026-01").await.unwrap();
    assert!(matches!(l.post(&sale("2026-01-20", 500)).await, Err(CoreError::PeriodClosed(_))));
    assert!(matches!(l.save_draft(&sale("2026-01-20", 500)).await, Err(CoreError::PeriodClosed(_))));
    assert!(matches!(l.update_draft(draft_id, &sale("2026-01-20", 1)).await, Err(CoreError::PeriodClosed(_))));
    assert!(matches!(l.close_period("2026-01").await, Err(CoreError::PeriodClosed(_))));
    for q in [
        "UPDATE periods SET status = 'open' WHERE period = '2026-01'",
        "DELETE FROM periods WHERE period = '2026-01'",
        "INSERT INTO journal_entries (entry_date, period, description) VALUES ('2026-01-31', '2026-01', 'x')",
        "UPDATE period_balances SET closing = 0",
        "DELETE FROM period_balances",
    ] {
        assert!(sql(p, q).await.is_err(), "應該被擋下：{q}");
    }
    let closing: i64 = sqlx::query_scalar(
        "SELECT closing FROM period_balances pb JOIN accounts a ON a.id = pb.account_id WHERE a.code = '1101' AND period = '2026-01'",
    )
    .fetch_one(p)
    .await
    .unwrap();
    assert_eq!(closing, 500);
}

#[tokio::test]
async fn cannot_close_with_drafts_or_out_of_order() {
    let l = ledger().await;
    l.post(&sale("2026-01-05", 500)).await.unwrap();
    l.post(&sale("2026-02-05", 500)).await.unwrap();
    assert!(l.close_period("2026-02").await.is_err(), "要先關一月");
    let id = l.save_draft(&sale("2026-01-06", 1)).await.unwrap();
    assert!(l.close_period("2026-01").await.is_err(), "有草稿不能關帳");
    l.delete_draft(id).await.unwrap();
    l.close_period("2026-01").await.unwrap();
    l.close_period("2026-02").await.unwrap();
}

// ---------- 條件 3：沖銷後餘額歸零 ----------

#[tokio::test]
async fn reversal_zeroes_balances() {
    let l = ledger().await;
    let p = l.pool();
    dimensions::create_type(p, "project", "專案").await.unwrap();
    dimensions::create_value(p, "project", "P01", "A 案").await.unwrap();
    let draft = JournalDraft::new(
        d("2026-03-10"),
        "含稅銷貨",
        "manual",
        vec![
            L::debit("1171", Money(105_000)).dim("project", "P01"),
            L::credit("4101", Money(100_000)).dim("project", "P01"),
            L::credit("2204", Money(5_000)),
        ],
    );
    let e = l.post(&draft).await.unwrap();
    assert!(balance(&l, "2026-03").await.iter().any(|(_, b)| *b != 0));

    let r = l.reverse(e.id, d("2026-03-31"), None).await.unwrap();
    assert!(balance(&l, "2026-03").await.iter().all(|(_, b)| *b == 0), "沖銷後每個科目餘額應為零");

    // 沖銷傳票保留維度、雙向關聯
    let rd = l.entry(r.id).await.unwrap();
    assert_eq!(rd.summary.reverses_id, Some(e.id));
    assert_eq!(rd.lines[0].credit, Money(105_000));
    assert_eq!(rd.lines[0].dimensions["project"], "P01");
    assert_eq!(l.entry(e.id).await.unwrap().summary.reversed_by, Some(r.id));

    // 不能重複沖銷、不能沖銷沖銷傳票
    assert!(matches!(l.reverse(e.id, d("2026-03-31"), None).await, Err(CoreError::AlreadyReversed(_))));
    assert!(matches!(l.reverse(r.id, d("2026-03-31"), None).await, Err(CoreError::AlreadyReversed(_))));
    // 直接下 SQL 再插一張沖同一張也擋（reverses_id UNIQUE）
    assert!(sql(p, &format!("INSERT INTO journal_entries (entry_date, period, description, reverses_id) VALUES ('2026-03-31', '2026-03', 'x', {})", e.id)).await.is_err());
}

#[tokio::test]
async fn reversal_of_closed_period_entry_goes_to_open_period() {
    let l = ledger().await;
    let e = l.post(&sale("2026-01-05", 700)).await.unwrap();
    l.close_period("2026-01").await.unwrap();
    assert!(matches!(l.reverse(e.id, d("2026-01-31"), None).await, Err(CoreError::PeriodClosed(_))));
    l.reverse(e.id, d("2026-02-01"), None).await.unwrap();
    assert!(balance(&l, "2026-02").await.iter().all(|(_, b)| *b == 0));
    // 一月的快照不受影響
    assert!(balance(&l, "2026-01").await.iter().any(|(_, b)| *b != 0));
}

// ---------- 分析維度、自訂欄位、稽核紀錄 ----------

#[tokio::test]
async fn unknown_dimension_rejected() {
    let l = ledger().await;
    let mut draft = sale("2026-01-05", 100);
    draft.lines[0] = draft.lines[0].clone().dim("dept", "NOPE");
    assert!(matches!(l.post(&draft).await, Err(CoreError::DimensionNotFound(_))));
    assert!(l.entries(&EntryFilter::default()).await.unwrap().is_empty(), "失敗時整筆交易應回滾");
}

#[tokio::test]
async fn custom_fields_validated() {
    let l = ledger().await;
    let p = l.pool();
    custom_fields::create(
        p,
        &FieldDef { id: 0, entity: "journal_entry".into(), key: "approver".into(), label: "核准人".into(), field_type: "text".into(), required: true, options: vec![] },
    )
    .await
    .unwrap();
    custom_fields::create(
        p,
        &FieldDef { id: 0, entity: "journal_entry".into(), key: "channel".into(), label: "通路".into(), field_type: "select".into(), required: false, options: vec!["門市".into(), "網路".into()] },
    )
    .await
    .unwrap();
    let mut draft = sale("2026-01-05", 100);
    assert!(matches!(l.post(&draft).await, Err(CoreError::CustomField { .. })), "必填");
    draft.extra = serde_json::json!({"approver": "王小明", "channel": "電話"});
    assert!(matches!(l.post(&draft).await, Err(CoreError::CustomField { .. })), "選項不在清單");
    draft.extra = serde_json::json!({"approver": "王小明", "unknown": 1});
    assert!(matches!(l.post(&draft).await, Err(CoreError::CustomField { .. })), "未定義欄位");
    draft.extra = serde_json::json!({"approver": "王小明", "channel": "網路"});
    let e = l.post(&draft).await.unwrap();
    assert_eq!(l.entry(e.id).await.unwrap().extra["channel"], "網路");
}

#[tokio::test]
async fn audit_log_records_actions() {
    let l = ledger().await;
    let p = l.pool();
    let e = l.post(&sale("2026-01-05", 100)).await.unwrap();
    l.reverse(e.id, d("2026-01-06"), None).await.unwrap();
    l.close_period("2026-01").await.unwrap();
    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log ORDER BY id").fetch_all(p).await.unwrap();
    for a in ["chart.apply_template", "journal.post", "journal.reverse", "period.close"] {
        assert!(actions.iter().any(|x| x == a), "缺少稽核紀錄 {a}");
    }
}

#[tokio::test]
async fn entry_numbers_sequential_per_period() {
    let l = ledger().await;
    let a = l.post(&sale("2026-01-05", 1)).await.unwrap();
    let draft = l.save_draft(&sale("2026-01-06", 1)).await.unwrap();
    let b = l.post(&sale("2026-01-07", 1)).await.unwrap();
    let c = l.post_draft(draft).await.unwrap();
    let x = l.post(&sale("2026-02-01", 1)).await.unwrap();
    assert_eq!([a.entry_no, b.entry_no, c.entry_no, x.entry_no], ["202601-0001", "202601-0002", "202601-0003", "202602-0001"]);
}

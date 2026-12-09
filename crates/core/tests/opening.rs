//! 新公司開帳：基準日 2026-12-31，舊帳期末餘額（單位：元）
//! 現金 5,000、銀行存款 200,000、應收帳款 42,000（C001 兩張 30,000、12,000）、
//! 商品存貨 50,000（未用買賣業模組，不需明細）、應付帳款 8,000（V001）、
//! 資本 250,000、累積盈虧 39,000。借貸各 297,000。

use chrono::NaiveDate;
use erp_core::arap::{ArAp, Counterparty, DocKind, NewSettlement};
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::opening::{self, NewOpenItem, OpeningBalance};
use erp_core::{db, reports, Money};
use sqlx::SqlitePool;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

async fn setup() -> (SqlitePool, ArAp) {
    let pool = db::open_in_memory().await.unwrap();
    let arap = ArAp::new(pool.clone());
    for (code, name, kind) in [("C001", "大安商行", "customer"), ("V001", "信義批發", "vendor")] {
        arap.create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: None, kind: kind.into() }).await.unwrap();
    }
    opening::set_cutoff(&pool, d("2026-12-31")).await.unwrap();
    for (kind, cp, inv, due, amt) in [
        ("receivable", "C001", "AB00000011", "2026-11-30", 30_000),
        ("receivable", "C001", "AB00000012", "2027-01-31", 12_000),
        ("payable", "V001", "CD00000021", "2027-01-15", 8_000),
    ] {
        opening::add_item(
            &pool,
            &NewOpenItem {
                kind: kind.into(),
                counterparty_code: cp.into(),
                invoice_no: Some(inv.into()),
                invoice_date: Some(d("2026-10-31")),
                due_date: Some(d(due)),
                amount: y(amt),
                memo: String::new(),
            },
        )
        .await
        .unwrap();
    }
    (pool, arap)
}

fn tb(items: &[(&str, i64, i64)]) -> Vec<OpeningBalance> {
    items.iter().map(|(c, dr, cr)| OpeningBalance { account_code: c.to_string(), debit: y(*dr), credit: y(*cr) }).collect()
}

fn full() -> Vec<OpeningBalance> {
    tb(&[
        ("1101", 5_000, 0),
        ("1103", 200_000, 0),
        ("1171", 42_000, 0),
        ("1301", 50_000, 0),
        ("2171", 0, 8_000),
        ("3101", 0, 250_000),
        ("3350", 0, 39_000),
    ])
}

async fn gl(pool: &SqlitePool, code: &str) -> i64 {
    let t = reports::trial_balance(pool, d("2026-01-01"), d("2027-12-31"), &None).await.unwrap();
    t.lines.iter().find(|l| l.code == code).map(|l| l.closing.0).unwrap_or(0)
}

#[tokio::test]
async fn opening_balances_and_open_items() {
    let (pool, arap) = setup().await;
    // 有明細的科目會被標出來，金額由明細決定
    let rows = opening::balance_rows(&pool).await.unwrap();
    let ar = rows.iter().find(|r| r.code == "1171").unwrap();
    assert!(ar.controlled);
    assert_eq!(ar.detail_balance, y(42_000));
    assert!(!rows.iter().find(|r| r.code == "1301").unwrap().controlled);
    assert!(rows.iter().all(|r| r.code != "4101"), "損益科目不在期初試算表");

    let entry = opening::finalize(&pool, &full()).await.unwrap();
    assert!(entry.is_some());
    let st = opening::status(&pool).await.unwrap();
    assert!(st.done);
    assert_eq!(st.clearing_balance, 0);

    // 資產負債表與舊帳一致
    let bs = reports::balance_sheet(&pool, d("2026-12-31")).await.unwrap();
    assert!(bs.balanced);
    assert_eq!(bs.assets.total.0, y(297_000));
    assert_eq!(gl(&pool, "1171").await, y(42_000));
    assert_eq!(gl(&pool, "2171").await, y(8_000));
    assert_eq!(gl(&pool, "3350").await, y(39_000));
    assert_eq!(gl(&pool, opening::CLEARING_CODE).await, 0);

    // 期初應收保留原到期日，帳齡照原到期日計算；可以逐張收款沖銷
    let open = arap.documents(DocKind::Receivable, true).await.unwrap();
    assert_eq!(open.len(), 2);
    let first = open.iter().find(|x| x.total.0 == y(30_000)).unwrap();
    assert_eq!(first.due_date.to_string(), "2026-11-30");
    // 基準日 2026-12-31：11/30 到期的 30,000 已逾期 31 天，2027-01-31 到期的 12,000 未到期
    let aging = arap.aging(DocKind::Receivable, d("2026-12-31")).await.unwrap();
    assert_eq!((aging[0].d31_60.0, aging[0].not_due.0, aging[0].d1_30.0), (y(30_000), y(12_000), 0));
    arap.settle(&NewSettlement { doc_no: first.doc_no.clone(), settle_date: d("2027-01-05"), amount: Money(y(30_000)), cash_account_code: "1103".into() })
        .await
        .unwrap();
    assert_eq!(gl(&pool, "1171").await, y(12_000));

    // 完成後鎖定
    let more = NewOpenItem {
        kind: "receivable".into(),
        counterparty_code: "C001".into(),
        invoice_no: None,
        invoice_date: None,
        due_date: None,
        amount: y(1),
        memo: String::new(),
    };
    assert!(opening::add_item(&pool, &more).await.is_err());
    assert!(opening::finalize(&pool, &full()).await.is_err());
    assert!(opening::set_cutoff(&pool, d("2027-12-31")).await.is_err());
}

#[tokio::test]
async fn finalize_rejects_mismatches() {
    let (pool, _) = setup().await;
    // 應收帳款金額與明細不符
    let mut wrong_ar = full();
    wrong_ar[2].debit = y(40_000);
    wrong_ar[1].debit = y(202_000);
    let e = opening::finalize(&pool, &wrong_ar).await.unwrap_err().to_string();
    assert!(e.contains("1171"), "{e}");
    // 借貸不平衡
    let mut unbalanced = full();
    unbalanced[0].debit = y(6_000);
    assert!(opening::finalize(&pool, &unbalanced).await.is_err());
    // 損益科目不能放進期初
    let mut pl = full();
    pl.push(OpeningBalance { account_code: "4101".into(), debit: 0, credit: y(1) });
    assert!(opening::finalize(&pool, &pl).await.is_err());
    // 都失敗後狀態不變，修正後可以完成
    assert!(!opening::is_done(&pool).await.unwrap());
    opening::finalize(&pool, &full()).await.unwrap();
}

#[tokio::test]
async fn cutoff_cannot_change_after_details() {
    let (pool, _) = setup().await;
    assert!(opening::set_cutoff(&pool, d("2027-01-31")).await.is_err());
}

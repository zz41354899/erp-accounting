//! M2 通過條件：用一份手算過的範例帳（2025 全年，見 samples/sample-2025.json）對帳，報表完全一致。
//!
//! 以下預期數字全部是手算（單位：元），不是由程式產生：
//!
//! 銀行存款 1103：2,000,000 − 126,000 − 租金 360,000 − 薪資 600,000 + 262,500 − 315,000
//!               −10,000 + 10,000（誤記與沖銷）+ 400,000 − 420,000 + 1,200 = 842,700
//! 庫存現金 1101：105,000 − 3,800 = 101,200
//! 應收帳款 1171：262,500 − 262,500 + 525,000 − 52,500 − 400,000 = 72,500
//! 商品存貨 1301：300,000 − 150,000 + 400,000 − 60,000 − 300,000 + 30,000 = 220,000
//! 進項稅額 1414：6,000 + 15,000 + 20,000 = 41,000
//! 辦公設備 1641：120,000；累計折舊 1642：20,000（貸）
//! 應付帳款 2171：315,000 − 315,000 + 420,000 − 420,000 = 0
//! 銷項稅額 2204：12,500 + 5,000 + 25,000 − 2,500 = 40,000
//! 資本 3101：2,000,000
//! 銷貨收入 4101：250,000 + 100,000 + 500,000 = 850,000；銷貨退回 4102：50,000
//! 銷貨成本 5101：150,000 + 60,000 + 300,000 − 30,000 = 480,000
//! 薪資 6101：600,000；租金 6102：360,000；文具 6103：3,800；廣告 6108：0；折舊 6115：20,000
//! 利息收入 7101：1,200
//!
//! 營業收入淨額 800,000，毛利 320,000，營業費用 983,800，營業損失 663,800，
//! 稅前及本期淨損 662,600。
//! 資產合計 1,377,400 = 負債 40,000 + 權益（2,000,000 − 662,600 = 1,337,400）。
//! 餘額式試算表借貸合計各 2,911,200。
//! 6 月底銀行存款 1,341,500；下半年借 401,200、貸 900,000。
//! 維度：業務部（SALES）銷貨 750,000、退回 50,000；網路部（ONLINE）銷貨 100,000。

use chrono::NaiveDate;
use erp_core::db::open_in_memory;
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::reports::{self, DimFilter};
use erp_core::sample::load_sample_2025;
use erp_core::service::Ledger;
use erp_core::Money;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// 元 → 系統金額
fn y(v: i64) -> Money {
    Money(v * MINOR_UNIT_SCALE)
}

async fn loaded() -> Ledger {
    let pool = open_in_memory().await.unwrap();
    load_sample_2025(&pool).await.unwrap();
    Ledger::new(pool)
}

fn dim(s: &str) -> Option<DimFilter> {
    DimFilter::parse(s).unwrap()
}

#[tokio::test]
async fn trial_balance_matches_hand_calculation() {
    let l = loaded().await;
    let tb = reports::trial_balance(l.pool(), d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    let expect = [
        ("1101", 101_200), ("1103", 842_700), ("1171", 72_500), ("1301", 220_000), ("1414", 41_000),
        ("1641", 120_000), ("1642", 20_000), ("2171", 0), ("2204", 40_000), ("3101", 2_000_000),
        ("4101", 850_000), ("4102", 50_000), ("5101", 480_000), ("6101", 600_000), ("6102", 360_000),
        ("6103", 3_800), ("6108", 0), ("6115", 20_000), ("7101", 1_200),
    ];
    for (code, v) in expect {
        let line = tb.lines.iter().find(|x| x.code == code).unwrap_or_else(|| panic!("缺少科目 {code}"));
        assert_eq!(line.closing, y(v), "科目 {code}");
    }
    assert_eq!(tb.lines.len(), expect.len(), "不應出現其他科目");
    assert_eq!(tb.total_closing_debit, y(2_911_200));
    assert_eq!(tb.total_closing_credit, y(2_911_200));
    assert_eq!(tb.total_debit, tb.total_credit);
}

#[tokio::test]
async fn income_statement_matches_hand_calculation() {
    let l = loaded().await;
    let is = reports::income_statement(l.pool(), d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    assert_eq!(is.revenue.total, y(800_000));
    assert_eq!(is.cost.total, y(480_000));
    assert_eq!(is.gross_profit, y(320_000));
    assert_eq!(is.expenses.total, y(983_800));
    assert_eq!(is.operating_income, y(-663_800));
    assert_eq!(is.non_operating_income.total, y(1_200));
    assert_eq!(is.income_before_tax, y(-662_600));
    assert_eq!(is.net_income, y(-662_600));
    let ret = is.revenue.lines.iter().find(|x| x.code == "4102").unwrap();
    assert_eq!(ret.amount, y(-50_000), "銷貨退回在收入段為負數");
}

#[tokio::test]
async fn income_statement_by_dimension() {
    let l = loaded().await;
    let sales = reports::income_statement(l.pool(), d("2025-01-01"), d("2025-12-31"), &dim("dept:SALES")).await.unwrap();
    assert_eq!(sales.revenue.total, y(700_000));
    assert_eq!(sales.expenses.total, Money::ZERO);
    let online = reports::income_statement(l.pool(), d("2025-01-01"), d("2025-12-31"), &dim("dept:ONLINE")).await.unwrap();
    assert_eq!(online.revenue.total, y(100_000));
    let h1 = reports::income_statement(l.pool(), d("2025-01-01"), d("2025-06-30"), &dim("dept:SALES")).await.unwrap();
    assert_eq!(h1.revenue.total, y(700_000));
    let tb = reports::trial_balance(l.pool(), d("2025-01-01"), d("2025-12-31"), &dim("dept:SALES")).await.unwrap();
    assert_eq!(tb.lines.iter().find(|x| x.code == "4101").unwrap().closing, y(750_000));
}

#[tokio::test]
async fn balance_sheet_matches_hand_calculation() {
    let l = loaded().await;
    let bs = reports::balance_sheet(l.pool(), d("2025-12-31")).await.unwrap();
    assert_eq!(bs.assets.total, y(1_377_400));
    assert_eq!(bs.liabilities.total, y(40_000));
    assert_eq!(bs.equity.total, y(1_337_400));
    assert_eq!(bs.current_profit, y(-662_600));
    assert!(bs.balanced);
    let dep = bs.assets.lines.iter().find(|x| x.code == "1642").unwrap();
    assert_eq!(dep.amount, y(-20_000), "累計折舊在資產段為減項");
}

#[tokio::test]
async fn ledgers_match_hand_calculation() {
    let l = loaded().await;
    let p = l.pool();
    let gl = reports::general_ledger(p, d("2025-07-01"), d("2025-12-31"), Some("1103"), &None).await.unwrap();
    assert_eq!(gl.len(), 1);
    assert_eq!(gl[0].opening, y(1_341_500));
    assert_eq!(gl[0].debit, y(401_200));
    assert_eq!(gl[0].credit, y(900_000));
    assert_eq!(gl[0].closing, y(842_700));
    assert_eq!(gl[0].months.len(), 6);
    assert_eq!(gl[0].months.last().unwrap().balance, y(842_700));

    let sl = reports::subsidiary_ledger(p, "1171", d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    assert_eq!(sl.opening, Money::ZERO);
    let balances: Vec<Money> = sl.lines.iter().map(|x| x.balance).collect();
    assert_eq!(balances, [y(262_500), y(0), y(525_000), y(472_500), y(72_500)]);
    assert_eq!(sl.closing, y(72_500));

    // 誤記與沖銷都在明細帳上，但餘額歸零
    let ad = reports::subsidiary_ledger(p, "6108", d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    assert_eq!(ad.lines.len(), 2);
    assert_eq!(ad.closing, Money::ZERO);
}

#[tokio::test]
async fn monthly_close_snapshots_match_reports() {
    let l = loaded().await;
    for m in 1..=11 {
        l.close_period(&format!("2025-{m:02}")).await.unwrap();
    }
    let snap: i64 = sqlx::query_scalar(
        "SELECT closing FROM period_balances pb JOIN accounts a ON a.id = pb.account_id WHERE a.code = '1103' AND period = '2025-06'",
    )
    .fetch_one(l.pool())
    .await
    .unwrap();
    assert_eq!(Money(snap), y(1_341_500));
    // 每個關帳月份、每個科目的快照都要等於報表重算的結果
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT pb.period, a.code, pb.closing FROM period_balances pb JOIN accounts a ON a.id = pb.account_id",
    )
    .fetch_all(l.pool())
    .await
    .unwrap();
    for (period, code, closing) in rows {
        let (_, end) = reports::period_bounds(&period).unwrap();
        let tb = reports::trial_balance(l.pool(), d("2025-01-01"), end, &None).await.unwrap();
        let calc = tb.lines.iter().find(|x| x.code == code).map(|x| x.closing_debit.0 - x.closing_credit.0).unwrap_or(0);
        assert_eq!(closing, calc, "{period} {code}");
    }
}

#[tokio::test]
async fn year_end_close_moves_profit_to_retained_earnings() {
    let l = loaded().await;
    assert!(l.close_year(2025).await.is_err(), "1–11 月未關帳不能年度結帳");
    for m in 1..=11 {
        l.close_period(&format!("2025-{m:02}")).await.unwrap();
    }
    let posted = l.close_year(2025).await.unwrap();
    assert_eq!(posted.len(), 2);
    assert!(l.close_year(2025).await.is_err(), "不能重複結帳");

    // 損益科目全部歸零，本期損益歸零，累積盈虧為淨損 662,600
    let tb = reports::trial_balance(l.pool(), d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    for line in tb.lines.iter().filter(|x| x.kind == "revenue" || x.kind == "expense") {
        assert_eq!(line.closing, Money::ZERO, "{} 應結清", line.code);
    }
    assert_eq!(tb.lines.iter().find(|x| x.code == "3353").unwrap().closing, Money::ZERO);
    assert_eq!(tb.lines.iter().find(|x| x.code == "3350").unwrap().closing, y(-662_600));

    // 損益表排除結帳傳票，結帳後重跑結果不變
    let is = reports::income_statement(l.pool(), d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    assert_eq!(is.net_income, y(-662_600));

    // 資產負債表：權益仍為 1,337,400，未結轉損益為零
    let bs = reports::balance_sheet(l.pool(), d("2025-12-31")).await.unwrap();
    assert_eq!(bs.current_profit, Money::ZERO);
    assert_eq!(bs.equity.total, y(1_337_400));
    assert!(bs.balanced);

    // 12 月已關帳；2026 年期初等於 2025 年期末
    assert!(l.periods().await.unwrap().iter().all(|p| p.status == "closed"));
    let tb26 = reports::trial_balance(l.pool(), d("2026-01-01"), d("2026-01-31"), &None).await.unwrap();
    assert_eq!(tb26.lines.iter().find(|x| x.code == "1103").unwrap().opening, y(842_700));
    assert_eq!(tb26.total_closing_debit, tb26.total_closing_credit);
}

#[tokio::test]
async fn backup_and_restore_roundtrip() {
    let dir = std::env::temp_dir().join(format!("erp-backup-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("ledger.db");
    let pool = erp_core::db::open(&db).await.unwrap();
    load_sample_2025(&pool).await.unwrap();
    let backup = dir.join("backup.db");
    erp_core::backup::backup_to(&pool, &backup).await.unwrap();
    assert_eq!(erp_core::backup::validate(&backup).await.unwrap(), 45);

    // 備份後再多記一筆，還原後應該回到備份時的狀態
    let l = Ledger::new(pool.clone());
    l.post(&erp_core::journal::JournalDraft::new(
        d("2025-12-31"),
        "備份後的傳票",
        "manual",
        vec![
            erp_core::journal::JournalLineDraft::debit("1101", y(1)),
            erp_core::journal::JournalLineDraft::credit("7101", y(1)),
        ],
    ))
    .await
    .unwrap();
    pool.close().await;

    assert!(erp_core::backup::stage_restore(&db, b"not a database").await.is_err());
    let bytes = std::fs::read(&backup).unwrap();
    erp_core::backup::stage_restore(&db, &bytes).await.unwrap();
    let saved = erp_core::backup::apply_pending(&db).unwrap().unwrap();
    assert!(saved.exists(), "原資料庫要保留");

    let pool = erp_core::db::open(&db).await.unwrap();
    let tb = reports::trial_balance(&pool, d("2025-01-01"), d("2025-12-31"), &None).await.unwrap();
    assert_eq!(tb.lines.iter().find(|x| x.code == "1101").unwrap().closing, y(101_200));
    pool.close().await;
    std::fs::remove_dir_all(&dir).unwrap();
}

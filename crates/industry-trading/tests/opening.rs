//! 買賣業期初庫存：A 100 個 × 200、B 50 個 × 100 = 25,000，記在基準日，不進 401，
//! 之後銷貨用期初成本計算移動平均。

use chrono::NaiveDate;
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::opening::{self, OpeningBalance};
use erp_industry_trading::documents::{self, Kind, NewLine, NewTradeDoc};
use erp_industry_trading::opening::{create_stock, OpeningStockLine};
use erp_industry_trading::{products, vat, TradingModule};
use erp_module_api::{activate, ModuleContext};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

#[tokio::test]
async fn opening_stock_feeds_moving_average_and_skips_vat() {
    let pool = erp_core::db::open_in_memory().await.unwrap();
    let ctx = ModuleContext::new(pool);
    activate(&ctx, &TradingModule).await.unwrap();
    for (sku, name) in [("A", "商品 A"), ("B", "商品 B")] {
        products::create(&ctx, &serde_json::from_value(serde_json::json!({"sku": sku, "name": name})).unwrap()).await.unwrap();
    }
    let line = |sku: &str, qty, cost| OpeningStockLine { sku: sku.into(), qty, unit_cost: y(cost) };
    // 沒設基準日不能輸入
    assert!(create_stock(&ctx, &[line("A", 1, 1)]).await.is_err());
    opening::set_cutoff(&ctx.pool, d("2026-12-31")).await.unwrap();
    create_stock(&ctx, &[line("A", 100, 200), line("B", 50, 100)]).await.unwrap();
    // 同一商品不能再輸入一次
    assert!(create_stock(&ctx, &[line("A", 1, 1)]).await.is_err());

    // 試算表裡商品存貨變成有明細的科目
    let rows = opening::balance_rows(&ctx.pool).await.unwrap();
    let inv = rows.iter().find(|r| r.code == "1301").unwrap();
    assert!(inv.controlled);
    assert_eq!(inv.detail_balance, y(25_000));
    let bad = vec![
        OpeningBalance { account_code: "1301".into(), debit: y(20_000), credit: 0 },
        OpeningBalance { account_code: "3101".into(), debit: 0, credit: y(20_000) },
    ];
    assert!(opening::finalize(&ctx.pool, &bad).await.is_err());
    let good = vec![
        OpeningBalance { account_code: "1301".into(), debit: y(25_000), credit: 0 },
        OpeningBalance { account_code: "3101".into(), debit: 0, credit: y(25_000) },
    ];
    opening::finalize(&ctx.pool, &good).await.unwrap();

    // 1 月銷貨 A 10 個，成本用期初平均 200
    let sale = NewTradeDoc {
        kind: Kind::Sale,
        date: d("2027-01-10"),
        counterparty_code: None,
        payment: "cash".into(),
        cash_account_code: None,
        credit_days: None,
        ref_doc_no: None,
        invoice_no: None,
        invoice_format: None,
        tax_type: None,
        deduction_code: None,
        tax: None,
        lines: vec![NewLine { sku: "A".into(), qty: 10, unit_price: y(300) }],
        memo: None,
    };
    let no = documents::create(&ctx, &sale).await.unwrap();
    assert_eq!(documents::get(&ctx, &no).await.unwrap().0.cost_total, y(2_000));
    let a = products::list(&ctx).await.unwrap().into_iter().find(|p| p.sku == "A").unwrap();
    assert_eq!((a.stock_qty, a.stock_cost), (90, y(18_000)));

    // 期初庫存單不列入 401（2026 年 11–12 月期）
    let rep = vat::report(&ctx, "2026-11", 0).await.unwrap();
    assert!(rep.lines.is_empty());
    assert_eq!(rep.summary.purchases_deductible, 0);
    // 單據清單標示為期初
    let docs = documents::list(&ctx, None, None, None).await.unwrap();
    assert!(docs.iter().any(|x| x.is_opening && x.doc_no.starts_with("OP-")));
}

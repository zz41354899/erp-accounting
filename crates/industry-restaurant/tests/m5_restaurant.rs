//! M5 餐飲業：2026 年 3 月模擬一家麵店，手算結果（單位：元）。
//!
//! 菜單（含稅）：M01 牛肉麵 210（牛肉 0.15、麵 0.2、青菜 0.05 公斤），M02 陽春麵 84（麵 0.2、青菜 0.05）
//! 03/01 賒購牛肉 10 公斤 4,000＋稅 200（有發票）；市場現購麵 20 公斤 1,200、青菜 5 公斤 400（無發票）
//! 03/02 日結：牛肉麵 30、陽春麵 20，含稅 7,980 → 未稅 7,600、稅 380；現金 4,000、刷卡 2,980、外送 1,000
//!       扣料：牛肉 4.5 公斤 1,800、麵 10 公斤 600、青菜 2.5 公斤 200 → 成本 2,600（牛肉麵 2,280、陽春麵 320）
//! 03/03 日結：牛肉麵 40，含稅 8,400 → 未稅 8,000、稅 400，全部現金
//!       扣料：牛肉 6 公斤（帳上只剩 5.5，暫為 −0.5）2,400、麵 8 公斤 480、青菜 2 公斤 160 → 3,040
//! 03/04 現購牛肉 10 公斤 4,200＋稅 210（有發票）→ 結存 9.5 公斤 4,000
//! 03/05 盤點：牛肉 9 公斤（盤損 0.5 公斤 × 平均 421.0526 = 210.53）、麵 2 公斤（無差異）、青菜 0（盤損 40）→ 盤損 250.53
//! 03/06 信用卡撥款 2,980，手續費 60，入帳 2,920；外送 1,000 尚未撥款
//! 食材存貨 = 9,800 − 2,600 − 3,040 − 250.53 = 3,909.47 = 牛肉 3,789.47＋麵 120（金額算到分）

use chrono::NaiveDate;
use erp_core::arap::Counterparty;
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::{reports, settings};
use erp_industry_restaurant::catalog::{self, NewIngredient, NewMenuItem, RecipeLine};
use erp_industry_restaurant::ops::{self, CountLine, NewCount, NewDailySale, NewPurchase, NewSettlement, PurchaseLine, SaleItem, SalePayment};
use erp_industry_restaurant::{report, RestaurantModule};
use erp_module_api::{activate, ModuleContext};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

async fn setup() -> ModuleContext {
    let ctx = ModuleContext::new(erp_core::db::open_in_memory().await.unwrap());
    activate(&ctx, &RestaurantModule).await.unwrap();
    ctx.arap
        .create_counterparty(&Counterparty { id: 0, code: "V001".into(), name: "大成肉品".into(), tax_id: Some("53100783".into()), kind: "vendor".into() })
        .await
        .unwrap();
    for (code, name) in [("BEEF", "牛肉"), ("NOOD", "麵條"), ("VEG", "青菜")] {
        catalog::create_ingredient(&ctx, &NewIngredient { code: code.into(), name: name.into(), unit: "公斤".into() }).await.unwrap();
    }
    for (code, name, price) in [("M01", "牛肉麵", 210), ("M02", "陽春麵", 84)] {
        catalog::create_menu_item(&ctx, &NewMenuItem { code: code.into(), name: name.into(), category: "麵食".into(), price: y(price) }).await.unwrap();
    }
    let r = |i: &str, q: f64| RecipeLine { ingredient: i.into(), ingredient_name: String::new(), unit: String::new(), qty: q };
    catalog::set_recipe(&ctx, "M01", &[r("BEEF", 0.15), r("NOOD", 0.2), r("VEG", 0.05)]).await.unwrap();
    catalog::set_recipe(&ctx, "M02", &[r("NOOD", 0.2), r("VEG", 0.05)]).await.unwrap();
    ctx
}

fn purchase(date: &str, vendor: Option<&str>, payment: &str, invoice: Option<&str>, lines: &[(&str, f64, i64)]) -> NewPurchase {
    NewPurchase {
        date: d(date),
        counterparty_code: vendor.map(Into::into),
        payment: payment.into(),
        invoice_no: invoice.map(Into::into),
        tax: None,
        cash_account_code: None,
        credit_days: None,
        memo: String::new(),
        lines: lines.iter().map(|(i, q, a)| PurchaseLine { ingredient: i.to_string(), qty: *q, amount: y(*a) }).collect(),
    }
}

fn sale(date: &str, items: &[(&str, i64)], pays: &[(&str, i64)]) -> NewDailySale {
    NewDailySale {
        date: d(date),
        items: items.iter().map(|(c, q)| SaleItem { code: c.to_string(), qty: *q }).collect(),
        payments: pays.iter().map(|(m, a)| SalePayment { method: m.to_string(), amount: y(*a) }).collect(),
        invoice_from: None,
        invoice_to: None,
        invoice_count: 0,
        memo: String::new(),
    }
}

async fn simulate_march(ctx: &ModuleContext) {
    ops::create_purchase(ctx, &purchase("2026-03-01", Some("V001"), "credit", Some("AB00000001"), &[("BEEF", 10.0, 4_000)])).await.unwrap();
    ops::create_purchase(ctx, &purchase("2026-03-01", None, "cash", None, &[("NOOD", 20.0, 1_200), ("VEG", 5.0, 400)])).await.unwrap();
    ops::close_day(ctx, &sale("2026-03-02", &[("M01", 30), ("M02", 20)], &[("cash", 4_000), ("card", 2_980), ("delivery", 1_000)])).await.unwrap();
    ops::close_day(ctx, &sale("2026-03-03", &[("M01", 40)], &[("cash", 8_400)])).await.unwrap();
    ops::create_purchase(ctx, &purchase("2026-03-04", None, "cash", Some("AB00000002"), &[("BEEF", 10.0, 4_200)])).await.unwrap();
    let cl = |i: &str, q: f64| CountLine { ingredient: i.into(), qty: q };
    let (_, variance) = ops::count(ctx, &NewCount { date: d("2026-03-05"), lines: vec![cl("BEEF", 9.0), cl("NOOD", 2.0), cl("VEG", 0.0)] }).await.unwrap();
    assert_eq!(variance, -25_053);
    ops::settle(ctx, &NewSettlement { date: d("2026-03-06"), method: "card".into(), gross: y(2_980), fee: y(60), bank_account_code: None }).await.unwrap();
}

async fn gl(ctx: &ModuleContext, code: &str) -> i64 {
    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-03-31"), &None).await.unwrap();
    tb.lines.iter().find(|l| l.code == code).map(|l| l.closing.0).unwrap_or(0)
}

#[tokio::test]
async fn ingredient_stock_equals_general_ledger() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    let ing = catalog::ingredients(&ctx).await.unwrap();
    let get = |c: &str| ing.iter().find(|i| i.sku == c).unwrap().clone();
    assert_eq!((get("BEEF").stock_milli, get("BEEF").stock_cost), (9_000, 378_947));
    assert_eq!((get("NOOD").stock_milli, get("NOOD").stock_cost), (2_000, y(120)));
    assert_eq!((get("VEG").stock_milli, get("VEG").stock_cost), (0, 0));
    let stock: i64 = ing.iter().map(|i| i.stock_cost).sum();
    assert_eq!(stock, 390_947);
    assert_eq!(gl(&ctx, "1331").await, stock, "食材庫存必須等於總帳原料科目");

    assert_eq!(gl(&ctx, "4111").await, y(15_600));
    assert_eq!(gl(&ctx, "2204").await, y(780));
    assert_eq!(gl(&ctx, "1414").await, y(410));
    assert_eq!(gl(&ctx, "5111").await, y(5_640));
    assert_eq!(gl(&ctx, "5105").await, 25_053);
    assert_eq!(gl(&ctx, "2171").await, y(4_200));
    assert_eq!(gl(&ctx, "1173").await, 0, "信用卡已全部撥款");
    assert_eq!(gl(&ctx, "1175").await, y(1_000), "外送平台尚未撥款");
    assert_eq!(gl(&ctx, "6124").await, y(60));
    assert_eq!(gl(&ctx, "1103").await, y(2_920));
    assert_eq!(gl(&ctx, "1101").await, y(4_000 + 8_400 - 1_600 - 4_410));
    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-03-31"), &None).await.unwrap();
    assert_eq!(tb.total_closing_debit, tb.total_closing_credit);
}

#[tokio::test]
async fn analysis_food_cost_and_vat() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    let a = report::analysis(&ctx, d("2026-03-01"), d("2026-03-31")).await.unwrap();
    assert_eq!((a.days, a.gross, a.net, a.tax), (2, y(16_380), y(15_600), y(780)));
    assert_eq!((a.recipe_cost, a.count_loss), (y(5_640), 25_053));
    assert_eq!(a.food_cost_rate_bp, 3775);
    let m01 = a.items.iter().find(|i| i.code == "M01").unwrap();
    assert_eq!((m01.qty, m01.amount, m01.cost), (70, y(14_700), y(2_280 + 3_040)));
    let m02 = a.items.iter().find(|i| i.code == "M02").unwrap();
    assert_eq!(m02.cost, y(320));
    let delivery = a.unsettled.iter().find(|p| p.method == "delivery").unwrap();
    assert_eq!(delivery.amount, y(1_000));

    // 品項理論成本：牛肉平均 421.05／公斤、麵 60、青菜用最近進價 80 → 63.16＋12＋4 = 79.16，成本率 79.16 ÷ 200
    let mc = catalog::menu_costs(&ctx).await.unwrap();
    let m = mc.iter().find(|x| x.code == "M01").unwrap();
    assert_eq!((m.net_price, m.cost, m.cost_rate_bp), (y(200), 7_916, 3_958));

    let v = report::vat_summary(&ctx, "2026-03").await.unwrap();
    assert_eq!((v.sales_net, v.output_tax), (y(15_600), y(780)));
    assert_eq!((v.purchases_deductible, v.input_tax), (y(8_200), y(410)));
    assert_eq!(v.payable, y(370));
    assert_eq!(v.output_tax, gl(&ctx, "2204").await);
}

#[tokio::test]
async fn records_are_locked_and_validated() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    assert!(sqlx::query("UPDATE rst_daily_sales SET gross = 1").execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM rst_stock_moves").execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("UPDATE rst_purchases SET net = 1").execute(&ctx.pool).await.is_err());
    // 收款合計要等於營收
    assert!(ops::close_day(&ctx, &sale("2026-03-07", &[("M02", 1)], &[("cash", 80)])).await.is_err());
    // 不能補登早於最後異動日
    assert!(ops::create_purchase(&ctx, &purchase("2026-03-03", None, "cash", None, &[("BEEF", 1.0, 400)])).await.is_err());
    // 撥款不能超過未撥款餘額
    let over = NewSettlement { date: d("2026-03-07"), method: "delivery".into(), gross: y(1_001), fee: 0, bank_account_code: None };
    assert!(ops::settle(&ctx, &over).await.is_err());
}

#[tokio::test]
async fn small_business_mode_does_not_split_tax() {
    let ctx = setup().await;
    settings::set(&ctx.pool, "vat_mode", "small").await.unwrap();
    // 小規模營業人輸入實付金額（含稅），不拆稅
    ops::create_purchase(&ctx, &purchase("2026-03-01", None, "cash", Some("AB00000009"), &[("NOOD", 1.0, 105)])).await.unwrap();
    ops::close_day(&ctx, &sale("2026-03-02", &[("M02", 1)], &[("cash", 84)])).await.unwrap();
    assert_eq!(gl(&ctx, "4111").await, y(84));
    assert_eq!(gl(&ctx, "2204").await, 0);
    assert_eq!(gl(&ctx, "1414").await, 0, "小規模營業人進項稅額不扣抵");
    // 進貨含稅 105 全部進食材成本，扣 0.2 公斤 = 21
    assert_eq!(gl(&ctx, "5111").await, y(21));
    assert_eq!(gl(&ctx, "1331").await, y(84));
}

#[tokio::test]
async fn opening_ingredients_through_wizard_commands() {
    use erp_core::opening::{self, OpeningBalance};
    use erp_module_api::IndustryModule;
    use serde_json::json;
    let ctx = setup().await;
    opening::set_cutoff(&ctx.pool, d("2025-12-31")).await.unwrap();
    // 開帳精靈用與買賣業相同的指令與欄位
    RestaurantModule
        .handle(&ctx, "opening.stock", json!({"lines": [{"sku": "BEEF", "qty": 2.5, "unit_cost": y(400)}, {"sku": "NOOD", "qty": 10, "unit_cost": y(60)}]}))
        .await
        .unwrap();
    let rows = opening::balance_rows(&ctx.pool).await.unwrap();
    assert_eq!(rows.iter().find(|r| r.code == "1331").unwrap().detail_balance, y(1_600));
    opening::finalize(
        &ctx.pool,
        &[
            OpeningBalance { account_code: "1331".into(), debit: y(1_600), credit: 0 },
            OpeningBalance { account_code: "3101".into(), debit: 0, credit: y(1_600) },
        ],
    )
    .await
    .unwrap();
    // 期初後的日結用期初成本
    ops::create_purchase(&ctx, &purchase("2026-01-02", None, "cash", None, &[("VEG", 1.0, 80)])).await.unwrap();
    ops::close_day(&ctx, &sale("2026-01-02", &[("M02", 10)], &[("cash", 840)])).await.unwrap();
    assert_eq!(gl(&ctx, "5111").await, y(120 + 40));
}

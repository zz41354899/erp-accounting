//! M5 製造業：2026 年 4 月模擬一家木椅工廠，手算結果（單位：元，成本算到分）。
//!
//! 分攤率：直接人工每小時 200、製造費用每小時 150
//! 木椅 CHAIR 售價 1,500、標準工時 0.5；BOM：木材 4 公斤、螺絲 12 個、塗料 0.2 公升
//! 04/01 賒購（有發票）木材 500 公斤 25,000、螺絲 2,000 個 2,000，稅 1,350
//! 04/01 現購塗料 20 公升 6,000（無發票）
//! 04/02 工單 WO-202604-0001 木椅 100 張；依 BOM 領料：木材 400 公斤 20,000、螺絲 1,200 個 1,200、塗料 20 公升 6,000 → 27,200
//! 04/05 報工 30 小時：人工 6,000、製造費用 4,500；04/08 報工 22 小時：人工 4,400、製造費用 3,300
//! 04/10 完工良品 98、報廢 2：成本 45,400，單位成本 463.27；標準成本 272＋100＋75＝447，差異 +3.64%
//! 04/15 賒銷 60 張 × 1,500＝90,000，稅 4,500；銷貨成本 45,400 × 60 / 98 ＝ 27,795.92
//! 04/20 工單 WO-202604-0002 木椅 20 張，領木材 80 公斤 4,000、螺絲 240 個 240；報工 5 小時 1,000＋750 → 在製品 5,990
//! 04/30 實際直接人工 11,000、製造費用 8,000（一般傳票）→ 分攤 19,950，多分攤 950
//! 04/30 盤點木材 19 公斤（帳上 20）→ 盤損 50
//! 原料 1,510、在製品 5,990、製成品 17,604.08

use chrono::NaiveDate;
use erp_core::arap::Counterparty;
use erp_core::money::{Money, MINOR_UNIT_SCALE};
use erp_industry_manufacturing::catalog::{self, BomLine, NewItem, Rates};
use erp_industry_manufacturing::ops::{self, CountLine, NewCount, NewPurchase, NewSale, PurchaseLine, SaleLine};
use erp_industry_manufacturing::orders::{self, IssueLine, NewCompletion, NewIssue, NewLabor, NewWorkOrder};
use erp_industry_manufacturing::{report, ManufacturingModule};
use erp_module_api::{activate, JournalDraft, JournalLineDraft as L, ModuleContext};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

async fn gl(ctx: &ModuleContext, code: &str) -> i64 {
    sqlx::query_scalar("SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ?")
        .bind(code)
        .fetch_one(&ctx.pool)
        .await
        .unwrap()
}

async fn setup() -> ModuleContext {
    let ctx = ModuleContext::new(erp_core::db::open_in_memory().await.unwrap());
    activate(&ctx, &ManufacturingModule).await.unwrap();
    for (code, name, kind) in [("V001", "林木材行", "vendor"), ("C001", "好家居", "customer")] {
        ctx.arap.create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: None, kind: kind.into() }).await.unwrap();
    }
    let item = |code: &str, name: &str, kind: &str, unit: &str, price: i64, hours: f64| NewItem {
        code: code.into(),
        name: name.into(),
        kind: kind.into(),
        unit: unit.into(),
        sale_price: y(price),
        std_hours: hours,
    };
    for i in [
        item("WOOD", "木材", "material", "公斤", 0, 0.0),
        item("SCREW", "螺絲", "material", "個", 0, 0.0),
        item("PAINT", "塗料", "material", "公升", 0, 0.0),
        item("CHAIR", "木椅", "finished", "張", 1_500, 0.5),
    ] {
        catalog::create_item(&ctx, &i).await.unwrap();
    }
    let b = |m: &str, q: f64| BomLine { material: m.into(), material_name: String::new(), unit: String::new(), qty: q };
    catalog::set_bom(&ctx, "CHAIR", &[b("WOOD", 4.0), b("SCREW", 12.0), b("PAINT", 0.2)]).await.unwrap();
    catalog::set_rates(&ctx, &Rates { labor_rate: y(200), overhead_rate: y(150) }).await.unwrap();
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
        lines: lines.iter().map(|(i, q, a)| PurchaseLine { item: i.to_string(), qty: *q, amount: y(*a) }).collect(),
    }
}

fn labor(wo: &str, date: &str, hours: f64) -> NewLabor {
    NewLabor { wo_no: wo.into(), date: d(date), hours, memo: String::new() }
}

async fn simulate_april(ctx: &ModuleContext) {
    ops::create_purchase(ctx, &purchase("2026-04-01", Some("V001"), "credit", Some("AB00000001"), &[("WOOD", 500.0, 25_000), ("SCREW", 2_000.0, 2_000)]))
        .await
        .unwrap();
    ops::create_purchase(ctx, &purchase("2026-04-01", None, "cash", None, &[("PAINT", 20.0, 6_000)])).await.unwrap();
    let wo1 = orders::create(ctx, &NewWorkOrder { date: d("2026-04-02"), product: "CHAIR".into(), qty: 100.0, memo: String::new() }).await.unwrap();
    assert_eq!(wo1, "WO-202604-0001");
    let (_, cost) = orders::issue(ctx, &NewIssue { wo_no: wo1.clone(), date: d("2026-04-02"), lines: None, memo: String::new() }).await.unwrap();
    assert_eq!(cost, y(27_200));
    assert_eq!(orders::labor(ctx, &labor(&wo1, "2026-04-05", 30.0)).await.unwrap().1, y(6_000));
    orders::labor(ctx, &labor(&wo1, "2026-04-08", 22.0)).await.unwrap();
    let (total, unit) =
        orders::complete(ctx, &NewCompletion { wo_no: wo1.clone(), date: d("2026-04-10"), good_qty: 98.0, scrap_qty: 2.0, memo: String::new() }).await.unwrap();
    assert_eq!(total, y(45_400));
    assert_eq!(unit, 46_327);
    ops::create_sale(
        ctx,
        &NewSale {
            date: d("2026-04-15"),
            counterparty_code: Some("C001".into()),
            payment: "credit".into(),
            invoice_no: Some("AB12345678".into()),
            tax: None,
            cash_account_code: None,
            credit_days: None,
            memo: String::new(),
            lines: vec![SaleLine { item: "CHAIR".into(), qty: 60.0, unit_price: None }],
        },
    )
    .await
    .unwrap();
    let wo2 = orders::create(ctx, &NewWorkOrder { date: d("2026-04-20"), product: "CHAIR".into(), qty: 20.0, memo: String::new() }).await.unwrap();
    let il = |m: &str, q: f64| IssueLine { material: m.into(), qty: q };
    orders::issue(ctx, &NewIssue { wo_no: wo2.clone(), date: d("2026-04-20"), lines: Some(vec![il("WOOD", 80.0), il("SCREW", 240.0)]), memo: String::new() })
        .await
        .unwrap();
    orders::labor(ctx, &labor(&wo2, "2026-04-21", 5.0)).await.unwrap();
    ctx.ledger
        .post(&JournalDraft::new(
            d("2026-04-30"),
            "四月工廠薪資與費用",
            "manual",
            vec![L::debit("5201", Money(y(11_000))), L::debit("5203", Money(y(8_000))), L::credit("1101", Money(y(19_000)))],
        ))
        .await
        .unwrap();
    ops::count(ctx, &NewCount { date: d("2026-04-30"), lines: vec![CountLine { item: "WOOD".into(), qty: 19.0 }, CountLine { item: "SCREW".into(), qty: 560.0 }] })
        .await
        .unwrap();
}

#[tokio::test]
async fn job_costing_matches_hand_calculation() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    assert_eq!(gl(&ctx, "1331").await, y(1_510));
    assert_eq!(gl(&ctx, "1321").await, y(5_990));
    assert_eq!(gl(&ctx, "1311").await, 1_760_408);
    assert_eq!(gl(&ctx, "5101").await, 2_779_592);
    assert_eq!(gl(&ctx, "4101").await, -y(90_000));
    assert_eq!(gl(&ctx, "2204").await, -y(4_500));
    assert_eq!(gl(&ctx, "1414").await, y(1_350));
    assert_eq!(gl(&ctx, "2171").await, -y(28_350));
    assert_eq!(gl(&ctx, "1171").await, y(94_500));
    assert_eq!(gl(&ctx, "5105").await, y(50));
    // 製造成本群組淨額 = 多分攤 950（貸餘）
    let group: i64 = gl(&ctx, "5201").await + gl(&ctx, "5202").await + gl(&ctx, "5203").await + gl(&ctx, "5204").await;
    assert_eq!(group, -y(950));
    // 試算平衡
    let total: i64 = sqlx::query_scalar("SELECT SUM(debit - credit) FROM posted_lines").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(total, 0);
}

#[tokio::test]
async fn analysis_reports_variance_absorption_and_reconciles() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    let a = report::analysis(&ctx, d("2026-04-01"), d("2026-04-30")).await.unwrap();
    assert_eq!(a.completed.len(), 1);
    let c = &a.completed[0];
    assert_eq!(c.order.unit_cost, Some(46_327));
    assert_eq!(c.std_unit_cost, Some(y(447)));
    assert_eq!(c.variance_bp, Some(364));
    assert_eq!(c.order.material, y(27_200));
    assert_eq!(c.order.hours, 52.0);
    assert_eq!(a.wip_total, y(5_990));
    assert_eq!(a.absorption.applied_labor, y(11_400));
    assert_eq!(a.absorption.applied_overhead, y(8_550));
    assert_eq!(a.absorption.under_applied, -y(950));
    assert_eq!(a.absorption.hours, 57.0);
    for row in &a.inventory {
        assert_eq!(row.detail, row.ledger, "{} 子帳與總帳不一致", row.label);
    }
    assert_eq!(a.margin_bp, Some(6_912));
    let v = report::vat_summary(&ctx, "2026-03").await.unwrap();
    assert_eq!((v.output_tax, v.input_tax, v.payable, v.invoice_count), (y(4_500), y(1_350), y(3_150), 1));
    // 工單明細：實際領用與標準用量
    let det = orders::detail(&ctx, "WO-202604-0001").await.unwrap();
    let wood = det["materials"].as_array().unwrap().iter().find(|m| m["code"] == "WOOD").unwrap();
    assert_eq!(wood["qty"], 400.0);
    assert_eq!(wood["std_qty"], 392.0); // 98 張 × 4 公斤
}

#[tokio::test]
async fn rejects_shortage_closed_orders_and_missing_rates() {
    let ctx = setup().await;
    ops::create_purchase(&ctx, &purchase("2026-04-01", None, "cash", None, &[("WOOD", 10.0, 500)])).await.unwrap();
    let wo = orders::create(&ctx, &NewWorkOrder { date: d("2026-04-02"), product: "CHAIR".into(), qty: 5.0, memo: String::new() }).await.unwrap();
    // 依 BOM 需要木材 20 公斤，只有 10 公斤
    let e = orders::issue(&ctx, &NewIssue { wo_no: wo.clone(), date: d("2026-04-02"), lines: None, memo: String::new() }).await.unwrap_err();
    assert!(e.message.contains("庫存不足"), "{}", e.message);
    // 整筆交易回復：木材仍是 10 公斤
    let items = catalog::items(&ctx, Some("material")).await.unwrap();
    assert_eq!(items.iter().find(|i| i.sku == "WOOD").unwrap().stock_qty, 10.0);
    // 沒有成本不能完工
    assert!(orders::complete(&ctx, &NewCompletion { wo_no: wo.clone(), date: d("2026-04-03"), good_qty: 5.0, scrap_qty: 0.0, memo: String::new() }).await.is_err());
    orders::issue(&ctx, &NewIssue { wo_no: wo.clone(), date: d("2026-04-02"), lines: Some(vec![IssueLine { material: "WOOD".into(), qty: 10.0 }]), memo: String::new() })
        .await
        .unwrap();
    orders::complete(&ctx, &NewCompletion { wo_no: wo.clone(), date: d("2026-04-03"), good_qty: 2.0, scrap_qty: 0.0, memo: String::new() }).await.unwrap();
    // 已結案工單不能再報工，資料庫也擋
    assert!(orders::labor(&ctx, &labor(&wo, "2026-04-04", 1.0)).await.is_err());
    assert!(sqlx::query("UPDATE mfg_work_orders SET good_qty = 3 WHERE wo_no = ?").bind(&wo).execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM mfg_wo_costs").execute(&ctx.pool).await.is_err());
    // 賣超過庫存
    let sale = NewSale {
        date: d("2026-04-05"),
        counterparty_code: None,
        payment: "cash".into(),
        invoice_no: None,
        tax: None,
        cash_account_code: None,
        credit_days: None,
        memo: String::new(),
        lines: vec![SaleLine { item: "CHAIR".into(), qty: 3.0, unit_price: None }],
    };
    assert!(ops::create_sale(&ctx, &sale).await.unwrap_err().message.contains("庫存不足"));
    // 未設定分攤率不能報工
    catalog::set_rates(&ctx, &Rates { labor_rate: 0, overhead_rate: 0 }).await.unwrap();
    let wo2 = orders::create(&ctx, &NewWorkOrder { date: d("2026-04-05"), product: "CHAIR".into(), qty: 1.0, memo: String::new() }).await.unwrap();
    assert!(orders::labor(&ctx, &labor(&wo2, "2026-04-05", 1.0)).await.unwrap_err().message.contains("分攤率"));
    // 原料不能當工單產品、製成品不能放進 BOM
    assert!(orders::create(&ctx, &NewWorkOrder { date: d("2026-04-05"), product: "WOOD".into(), qty: 1.0, memo: String::new() }).await.is_err());
    assert!(catalog::set_bom(&ctx, "CHAIR", &[BomLine { material: "CHAIR".into(), material_name: String::new(), unit: String::new(), qty: 1.0 }]).await.is_err());
}

#[tokio::test]
async fn opening_stock_splits_material_and_finished_goods() {
    use erp_core::opening::{self, OpeningBalance};
    use erp_module_api::IndustryModule;
    use serde_json::json;
    let ctx = setup().await;
    opening::set_cutoff(&ctx.pool, d("2025-12-31")).await.unwrap();
    ManufacturingModule
        .handle(&ctx, "opening.stock", json!({"lines": [{"sku": "WOOD", "qty": 100, "unit_cost": y(48)}, {"sku": "CHAIR", "qty": 10, "unit_cost": y(450)}]}))
        .await
        .unwrap();
    assert_eq!(gl(&ctx, "1331").await, y(4_800));
    assert_eq!(gl(&ctx, "1311").await, y(4_500));
    opening::finalize(
        &ctx.pool,
        &[
            OpeningBalance { account_code: "1331".into(), debit: y(4_800), credit: 0 },
            OpeningBalance { account_code: "1311".into(), debit: y(4_500), credit: 0 },
            OpeningBalance { account_code: "3101".into(), debit: 0, credit: y(9_300) },
        ],
    )
    .await
    .unwrap();
    // 開帳精靈用的商品清單指令：新增料件未填類別時為原料
    ManufacturingModule.handle(&ctx, "products.create", json!({"sku": "GLUE", "name": "膠水"})).await.unwrap();
    let items = catalog::items(&ctx, None).await.unwrap();
    assert_eq!(items.iter().find(|i| i.sku == "GLUE").unwrap().kind, "material");
    assert_eq!(items.iter().find(|i| i.sku == "CHAIR").unwrap().unit_cost, y(450));
}

#[tokio::test]
async fn module_registers_chart_and_menu() {
    use erp_module_api::IndustryModule;
    let ctx = setup().await;
    let name: String = sqlx::query_scalar("SELECT name FROM accounts WHERE code = '5204'").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(name, "已分攤製造費用");
    let mut c = ctx.pool.acquire().await.unwrap();
    assert_eq!(erp_core::chart::role_code(&mut *c, "mfg_wip").await.unwrap(), "1321");
    assert_eq!(ManufacturingModule.menu().len(), 5);
}

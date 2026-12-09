//! M5 營建業：2026 年第一季模擬一件住宅工程，手算結果（單位：元，收入算到分）。
//!
//! 合約 10,000,000（未稅）、業主保留款 5%；預算 材料 3,000,000、外包 4,000,000、人工 1,000,000、機具 500,000 → 預估成本 8,500,000
//! 一月成本 2,500,000（材料現購 1,200,000＋稅、下包賒帳 1,000,000＋稅保留 50,000、人工 300,000）
//! 01/31 第 1 期估驗 2,500,000，保留 125,000；認列 2,500,000 / 8,500,000 × 10,000,000 ＝ 2,941,176.47（29.41%）
//!       合約資產 2,941,176.47 與合約負債 2,500,000 互抵 → 合約資產淨額 441,176.47
//! 02 月成本 3,300,000，累計 5,800,000；02/15 追加 500,000（合約 10,500,000），外包預算改 4,800,000（預估 9,300,000）
//! 02/28 第 2 期估驗 3,500,000；認列 5,800,000 / 9,300,000 × 10,500,000 ＝ 6,548,387.10（本期 3,607,210.63）→ 合約資產淨額 548,387.10
//! 03 月成本 3,300,000，累計 9,100,000；03/20 第 3 期估驗 4,500,000（累計等於合約）
//! 03/31 完工：收入 10,500,000，毛利 1,400,000，合約資產與負債歸零
//! 04/30 請回業主保留款 525,000、支付下包保留款 225,000

use chrono::NaiveDate;
use erp_core::arap::Counterparty;
use erp_core::money::MINOR_UNIT_SCALE;
use erp_industry_construction::ops::{self, NewBilling, NewCost, NewRelease};
use erp_industry_construction::projects::{self, NewProject, Revision};
use erp_industry_construction::{recognize, report, ConstructionModule};
use erp_module_api::{activate, ModuleContext};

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
    activate(&ctx, &ConstructionModule).await.unwrap();
    for (code, name, kind) in [("C001", "陳先生", "customer"), ("S001", "大興水電工程行", "vendor"), ("V001", "永固建材行", "vendor")] {
        ctx.arap.create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: None, kind: kind.into() }).await.unwrap();
    }
    ctx
}

fn project(code: &str, contract: i64, budgets: &[(&str, i64)]) -> NewProject {
    NewProject {
        code: code.into(),
        name: format!("{code} 住宅新建工程"),
        customer_code: "C001".into(),
        contract_amount: y(contract),
        retention_bp: 500,
        start_date: d("2026-01-05"),
        end_date: Some(d("2026-03-31")),
        site: "台中市西屯區".into(),
        budgets: budgets.iter().map(|(k, v)| (k.to_string(), y(*v))).collect(),
    }
}

fn cost(p: &str, date: &str, cat: &str, vendor: Option<&str>, payment: &str, invoice: Option<&str>, net: i64, retention: i64) -> NewCost {
    NewCost {
        project: p.into(),
        date: d(date),
        category: cat.into(),
        counterparty_code: vendor.map(Into::into),
        payment: payment.into(),
        invoice_no: invoice.map(Into::into),
        net: y(net),
        tax: None,
        retention: y(retention),
        cash_account_code: None,
        credit_days: None,
        memo: String::new(),
    }
}

fn bill(p: &str, date: &str, amount: i64, invoice: &str) -> NewBilling {
    NewBilling { project: p.into(), date: d(date), amount: y(amount), invoice_no: Some(invoice.into()), tax: None, retention: None, credit_days: None, memo: String::new() }
}

async fn january(ctx: &ModuleContext) {
    projects::create(ctx, &project("H01", 10_000_000, &[("material", 3_000_000), ("subcontract", 4_000_000), ("labor", 1_000_000), ("equipment", 500_000)]))
        .await
        .unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-01-10", "material", None, "cash", Some("AB00000001"), 1_200_000, 0)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-01-20", "subcontract", Some("S001"), "credit", Some("AB00000002"), 1_000_000, 50_000)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-01-25", "labor", None, "cash", None, 300_000, 0)).await.unwrap();
    ops::create_billing(ctx, &bill("H01", "2026-01-31", 2_500_000, "CD00000001")).await.unwrap();
    let r = recognize::recognize(ctx, None, d("2026-01-31")).await.unwrap();
    assert_eq!(r[0].cum_revenue, 294_117_647);
    assert_eq!(r[0].pct_bp, 2941);
}

async fn february(ctx: &ModuleContext) {
    ops::create_cost(ctx, &cost("H01", "2026-02-05", "material", Some("V001"), "credit", Some("AB00000003"), 900_000, 0)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-02-10", "subcontract", Some("S001"), "credit", Some("AB00000004"), 2_000_000, 100_000)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-02-12", "equipment", None, "cash", Some("AB00000005"), 400_000, 0)).await.unwrap();
    projects::revise(
        ctx,
        &Revision { code: "H01".into(), contract_amount: Some(y(10_500_000)), budgets: [("subcontract".to_string(), y(4_800_000))].into(), memo: "追加車庫".into() },
    )
    .await
    .unwrap();
    ops::create_billing(ctx, &bill("H01", "2026-02-28", 3_500_000, "CD00000002")).await.unwrap();
    let r = recognize::recognize(ctx, Some("H01"), d("2026-02-28")).await.unwrap();
    assert_eq!(r[0].cum_revenue, 654_838_710);
    assert_eq!(r[0].revenue, 654_838_710 - 294_117_647);
    assert_eq!(r[0].pct_bp, 6237);
}

async fn march_and_april(ctx: &ModuleContext) {
    ops::create_cost(ctx, &cost("H01", "2026-03-05", "labor", None, "cash", None, 800_000, 0)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-03-10", "subcontract", Some("S001"), "credit", Some("AB00000006"), 1_500_000, 75_000)).await.unwrap();
    ops::create_cost(ctx, &cost("H01", "2026-03-15", "material", None, "cash", Some("AB00000007"), 1_000_000, 0)).await.unwrap();
    ops::create_billing(ctx, &bill("H01", "2026-03-20", 4_500_000, "CD00000003")).await.unwrap();
    let r = recognize::complete(ctx, "H01", d("2026-03-31")).await.unwrap();
    assert_eq!(r.cum_revenue, y(10_500_000));
    let rel = |kind: &str, amount: i64, cp: Option<&str>| NewRelease {
        kind: kind.into(),
        project: "H01".into(),
        date: d("2026-04-30"),
        amount: y(amount),
        counterparty_code: cp.map(Into::into),
        credit_days: None,
    };
    assert!(ops::release(ctx, &rel("receivable", 525_001, None)).await.is_err());
    ops::release(ctx, &rel("receivable", 525_000, None)).await.unwrap();
    ops::release(ctx, &rel("payable", 225_000, Some("S001"))).await.unwrap();
}

#[tokio::test]
async fn percentage_of_completion_month_by_month() {
    let ctx = setup().await;
    january(&ctx).await;
    assert_eq!(gl(&ctx, "4701").await, -294_117_647);
    assert_eq!(gl(&ctx, "1181").await, 294_117_647 - y(2_500_000));
    assert_eq!(gl(&ctx, "2133").await, 0);
    assert_eq!(gl(&ctx, "1176").await, y(125_000));
    assert_eq!(gl(&ctx, "2172").await, -y(50_000));
    // 工程成本標上工程維度（現金支付與保留款部分）
    let tagged: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(l.debit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id
         JOIN journal_line_dimensions jd ON jd.line_id = l.id JOIN dimension_values v ON v.id = jd.value_id
         WHERE a.code LIKE '570%' AND v.code = 'H01'",
    )
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(tagged, y(1_200_000 + 300_000 + 50_000));

    february(&ctx).await;
    assert_eq!(gl(&ctx, "4701").await, -654_838_710);
    assert_eq!(gl(&ctx, "1181").await, 654_838_710 - y(6_000_000));
    assert_eq!(gl(&ctx, "2133").await, 0);
    let o = report::overview(&ctx).await.unwrap();
    let h = &o.projects[0];
    assert_eq!((h.contract_amount, h.est_cost, h.cum_cost, h.billed), (y(10_500_000), y(9_300_000), y(5_800_000), y(6_000_000)));
    assert_eq!(h.contract_position, 654_838_710 - y(6_000_000));
    assert!(!h.stale);

    march_and_april(&ctx).await;
    assert_eq!(gl(&ctx, "4701").await, -y(10_500_000));
    assert_eq!(gl(&ctx, "5701").await, y(3_100_000));
    assert_eq!(gl(&ctx, "5702").await, y(4_500_000));
    assert_eq!(gl(&ctx, "5703").await, y(1_100_000));
    assert_eq!(gl(&ctx, "5704").await, y(400_000));
    assert_eq!(gl(&ctx, "1181").await, 0);
    assert_eq!(gl(&ctx, "2133").await, 0);
    assert_eq!(gl(&ctx, "1176").await, 0);
    assert_eq!(gl(&ctx, "2172").await, 0);
    assert_eq!(gl(&ctx, "1171").await, y(11_025_000));
    assert_eq!(gl(&ctx, "2171").await, -y(5_670_000));
    assert_eq!(gl(&ctx, "2204").await, -y(525_000));
    assert_eq!(gl(&ctx, "1414").await, y(400_000));
    assert_eq!(gl(&ctx, "1101").await, -y(3_830_000));
    let total: i64 = sqlx::query_scalar("SELECT SUM(debit - credit) FROM posted_lines").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(total, 0);
    let v = report::vat_summary(&ctx, "2026-01").await.unwrap();
    assert_eq!((v.output_tax, v.input_tax, v.invoice_count), (y(300_000), y(275_000), 2));
    // 完工後不能再記成本或修改合約
    assert!(ops::create_cost(&ctx, &cost("H01", "2026-04-10", "other", None, "cash", None, 1_000, 0)).await.is_err());
    assert!(sqlx::query("UPDATE con_projects SET contract_amount = 1 WHERE code = 'H01'").execute(&ctx.pool).await.is_err());
}

#[tokio::test]
async fn loss_contract_recognized_immediately() {
    let ctx = setup().await;
    projects::create(&ctx, &project("L01", 1_000_000, &[("material", 1_200_000)])).await.unwrap();
    ops::create_cost(&ctx, &cost("L01", "2026-03-10", "material", None, "cash", None, 300_000, 0)).await.unwrap();
    let r = recognize::recognize(&ctx, Some("L01"), d("2026-03-31")).await.unwrap();
    assert_eq!((r[0].cum_revenue, r[0].provision), (y(250_000), y(150_000)));
    // 25% 時：收入 250,000 − 成本 300,000 − 負債準備 150,000 ＝ 全部預估損失 200,000
    assert_eq!(-gl(&ctx, "4701").await - gl(&ctx, "5701").await - gl(&ctx, "5709").await, -y(200_000));
    ops::create_cost(&ctx, &cost("L01", "2026-04-10", "material", None, "cash", None, 600_000, 0)).await.unwrap();
    let r = recognize::recognize(&ctx, Some("L01"), d("2026-04-30")).await.unwrap();
    assert_eq!((r[0].cum_revenue, r[0].provision, r[0].provision_change), (y(750_000), y(50_000), -y(100_000)));
    // 不能認列比上次更早的日期
    assert!(recognize::recognize(&ctx, Some("L01"), d("2026-04-15")).await.is_err());
    ops::create_cost(&ctx, &cost("L01", "2026-05-10", "material", None, "cash", None, 300_000, 0)).await.unwrap();
    // 估驗未達合約金額不能完工
    assert!(recognize::complete(&ctx, "L01", d("2026-05-31")).await.is_err());
    ops::create_billing(&ctx, &bill("L01", "2026-05-20", 1_000_000, "CD00000009")).await.unwrap();
    recognize::complete(&ctx, "L01", d("2026-05-31")).await.unwrap();
    assert_eq!(gl(&ctx, "2251").await, 0);
    assert_eq!(gl(&ctx, "5709").await, 0);
    assert_eq!(-gl(&ctx, "4701").await - gl(&ctx, "5701").await, -y(200_000));
}

#[tokio::test]
async fn guards_and_overview_flags() {
    let ctx = setup().await;
    projects::create(&ctx, &project("G01", 1_000_000, &[("labor", 400_000)])).await.unwrap();
    // 估驗不能超過合約
    assert!(ops::create_billing(&ctx, &bill("G01", "2026-02-01", 1_000_001, "CD00000011")).await.unwrap_err().message.contains("超過合約"));
    // 保留款只限賒帳
    assert!(ops::create_cost(&ctx, &cost("G01", "2026-02-01", "labor", None, "cash", None, 100_000, 5_000)).await.is_err());
    // 未知類別
    assert!(ops::create_cost(&ctx, &cost("G01", "2026-02-01", "food", None, "cash", None, 100_000, 0)).await.is_err());
    // 開工前不能記成本
    assert!(ops::create_cost(&ctx, &cost("G01", "2026-01-01", "labor", None, "cash", None, 100_000, 0)).await.is_err());
    ops::create_cost(&ctx, &cost("G01", "2026-02-01", "labor", None, "cash", None, 500_000, 0)).await.unwrap();
    let r = recognize::recognize(&ctx, Some("G01"), d("2026-02-28")).await.unwrap();
    // 實際成本超過預估：比例以 100% 計並提示修正
    assert!(r[0].over_estimate);
    assert_eq!(r[0].pct_bp, 10_000);
    ops::create_cost(&ctx, &cost("G01", "2026-03-01", "labor", None, "cash", None, 10_000, 0)).await.unwrap();
    let o = report::overview(&ctx).await.unwrap();
    assert!(o.projects[0].stale && o.projects[0].over_estimate);
    // 資料不能刪改
    assert!(sqlx::query("DELETE FROM con_costs").execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("UPDATE con_recognitions SET cum_revenue = 0").execute(&ctx.pool).await.is_err());
}

#[tokio::test]
async fn module_registers_chart_and_commands() {
    use erp_module_api::IndustryModule;
    use serde_json::json;
    let ctx = setup().await;
    let name: String = sqlx::query_scalar("SELECT name FROM accounts WHERE code = '2133'").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(name, "合約負債－工程");
    ConstructionModule
        .handle(
            &ctx,
            "projects.create",
            json!({"code": "P9", "name": "辦公室裝修", "customer_code": "C001", "contract_amount": y(800_000), "retention_bp": 0,
                   "start_date": "2026-05-01", "budgets": {"subcontract": y(500_000), "material": y(100_000)}}),
        )
        .await
        .unwrap();
    let out = ConstructionModule.handle(&ctx, "projects.get", json!({"code": "P9"})).await.unwrap();
    let erp_module_api::Output::Json(v) = out else { panic!() };
    assert_eq!(v["project"]["est_cost"], y(600_000));
    assert_eq!(v["categories"].as_array().unwrap().len(), 5);
    assert_eq!(ConstructionModule.menu().len(), 4);
}

//! M4 通過條件：服務業模組不修改核心程式碼就能完成。
//!
//! 這裡驗證模組的帳務正確，「不修改核心」由 git diff 驗證（見 README）。
//! 2026 年 4 月模擬資料與手算結果（單位：元）：
//! 服務項目 S01 顧問 2,000/時、S02 設計 1,500/時
//! 專案 P001（客戶 C001）、P002（客戶 C002）
//! 工時：P001 04/02 S01 10 時 = 20,000；04/09 S02 4.5 時 = 6,750；04/20 S01 3 時 = 6,000
//!       P002 04/05 S01 2 時 = 4,000
//! 請款：04/15 P001 未稅 26,750、稅 1,338（1,337.5 四捨五入）；04/30 P002 未稅 4,000、稅 200
//! 成本：04/10 P001 外包現金 8,000＋稅 400；04/12 P001 材料賒帳 V001 3,000＋稅 150；
//!       04/18 P002 其他現金 1,000＋稅 50
//! 專案損益 P001：已請款 26,750、未請款 6,000、成本 11,000、毛利 15,750、工時 17.5
//!           P002：已請款 4,000、成本 1,000、毛利 3,000

use chrono::NaiveDate;
use erp_core::arap::{Counterparty, DocKind};
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::reports::{self, DimFilter};
use erp_core::settings;
use erp_industry_services::service::{self, BillInput, NewCost, NewProject, NewTime, Service};
use erp_industry_services::ServicesModule;
use erp_industry_trading::TradingModule;
use erp_module_api::{activate, IndustryModule, ModuleContext};
use serde_json::json;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

async fn setup() -> ModuleContext {
    let pool = erp_core::db::open_in_memory().await.unwrap();
    let ctx = ModuleContext::new(pool);
    activate(&ctx, &ServicesModule).await.unwrap();
    for (code, name, tax_id, kind) in [
        ("C001", "光華設計公司", Some("12345670"), "customer"),
        ("C002", "敦南建設", Some("87654322"), "customer"),
        ("V001", "信義印刷", Some("53100783"), "vendor"),
    ] {
        ctx.arap
            .create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: tax_id.map(Into::into), kind: kind.into() })
            .await
            .unwrap();
    }
    for (code, name, rate) in [("S01", "顧問", 2_000), ("S02", "設計", 1_500)] {
        service::create_service(&ctx, &Service { id: 0, code: code.into(), name: name.into(), unit: "小時".into(), rate: y(rate) }).await.unwrap();
    }
    for (code, name, cust) in [("P001", "品牌顧問案", "C001"), ("P002", "建案行銷", "C002")] {
        service::create_project(&ctx, &NewProject { code: code.into(), name: name.into(), customer_code: cust.into(), budget: y(200_000) })
            .await
            .unwrap();
    }
    ctx
}

fn time(date: &str, project: &str, svc: &str, hundredths: i64) -> NewTime {
    NewTime { date: d(date), project: project.into(), service: svc.into(), staff: "王小明".into(), quantity: hundredths, rate: None, description: String::new() }
}

fn cost(date: &str, project: &str, kind: &str, payment: &str, vendor: Option<&str>, net: i64) -> NewCost {
    NewCost {
        project: project.into(),
        date: d(date),
        kind: kind.into(),
        description: format!("{kind} 成本"),
        counterparty_code: vendor.map(Into::into),
        payment: payment.into(),
        net: y(net),
        tax: None,
        invoice_no: None,
        cash_account_code: None,
    }
}

async fn simulate_april(ctx: &ModuleContext) {
    for t in [
        time("2026-04-02", "P001", "S01", 1000),
        time("2026-04-09", "P001", "S02", 450),
        time("2026-04-20", "P001", "S01", 300),
        time("2026-04-05", "P002", "S01", 200),
    ] {
        service::create_time(ctx, &t).await.unwrap();
    }
    service::create_cost(ctx, &cost("2026-04-10", "P001", "subcontract", "cash", None, 8_000)).await.unwrap();
    service::create_cost(ctx, &cost("2026-04-12", "P001", "material", "credit", Some("V001"), 3_000)).await.unwrap();
    service::create_cost(ctx, &cost("2026-04-18", "P002", "other", "cash", None, 1_000)).await.unwrap();
    let bill = |p: &str, date: &str, inv: &str| BillInput {
        project: p.into(),
        date: d(date),
        invoice_no: Some(inv.into()),
        invoice_format: None,
        credit_days: None,
    };
    assert_eq!(service::bill(ctx, &bill("P001", "2026-04-15", "QA10000001")).await.unwrap(), "B-202604-0001");
    assert_eq!(service::bill(ctx, &bill("P002", "2026-04-30", "QA10000002")).await.unwrap(), "B-202604-0002");
}

async fn gl(ctx: &ModuleContext, code: &str) -> i64 {
    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-04-30"), &None).await.unwrap();
    tb.lines.iter().find(|l| l.code == code).map(|l| l.closing.0).unwrap_or(0)
}

#[tokio::test]
async fn billing_and_costs_post_to_general_ledger() {
    let ctx = setup().await;
    simulate_april(&ctx).await;

    let inv = service::invoices(&ctx).await.unwrap();
    let p1 = inv.iter().find(|i| i.project == "P001").unwrap();
    assert_eq!((p1.net, p1.tax, p1.total), (y(26_750), y(1_338), y(28_088)));

    // 總帳：勞務收入、銷項稅額、應收帳款
    assert_eq!(gl(&ctx, "4601").await, y(30_750));
    assert_eq!(gl(&ctx, "2204").await, y(1_538));
    assert_eq!(gl(&ctx, "1171").await, y(28_088 + 4_200));
    // 成本科目依類別
    assert_eq!(gl(&ctx, "5602").await, y(8_000));
    assert_eq!(gl(&ctx, "5603").await, y(3_000));
    assert_eq!(gl(&ctx, "5601").await, y(1_000));
    assert_eq!(gl(&ctx, "1414").await, y(600));
    assert_eq!(gl(&ctx, "2171").await, y(3_150));

    // 應收應付子帳與總帳一致
    let ar: i64 = ctx.arap.documents(DocKind::Receivable, true).await.unwrap().iter().map(|x| x.open.0).sum();
    assert_eq!(ar, gl(&ctx, "1171").await);
    let ap: i64 = ctx.arap.documents(DocKind::Payable, true).await.unwrap().iter().map(|x| x.open.0).sum();
    assert_eq!(ap, gl(&ctx, "2171").await);

    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-04-30"), &None).await.unwrap();
    assert_eq!(tb.total_closing_debit, tb.total_closing_credit);
}

#[tokio::test]
async fn project_profit_matches_hand_calculation() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    let rep = service::project_report(&ctx, None).await.unwrap();
    let p1 = rep.iter().find(|r| r.code == "P001").unwrap();
    assert_eq!((p1.billed, p1.unbilled, p1.costs, p1.margin, p1.hours), (y(26_750), y(6_000), y(11_000), y(15_750), 1750));
    let p2 = rep.iter().find(|r| r.code == "P002").unwrap();
    assert_eq!((p2.billed, p2.unbilled, p2.costs, p2.margin), (y(4_000), 0, y(1_000), y(3_000)));

    // 截至 04/15：只有前兩筆工時與兩筆成本
    let mid = service::project_report(&ctx, Some("2026-04-15")).await.unwrap();
    let p1 = mid.iter().find(|r| r.code == "P001").unwrap();
    assert_eq!((p1.billed, p1.unbilled, p1.costs), (y(26_750), 0, y(11_000)));

    // 所有專案的已請款收入加總 = 總帳勞務收入
    let billed: i64 = rep.iter().map(|r| r.billed).sum();
    assert_eq!(billed, gl(&ctx, "4601").await);
    let costs: i64 = rep.iter().map(|r| r.costs).sum();
    assert_eq!(costs, gl(&ctx, "5601").await + gl(&ctx, "5602").await + gl(&ctx, "5603").await);
}

#[tokio::test]
async fn core_reports_filter_by_project_dimension() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    let is = |p: &str| {
        let pool = ctx.pool.clone();
        let p = p.to_string();
        async move {
            reports::income_statement(&pool, d("2026-04-01"), d("2026-04-30"), &Some(DimFilter { type_code: "project".into(), value_code: p }))
                .await
                .unwrap()
        }
    };
    // 現金支付的專案成本有標專案維度，可直接用核心損益表依專案篩選
    assert_eq!(is("P001").await.cost.total.0, y(8_000));
    assert_eq!(is("P002").await.cost.total.0, y(1_000));
}

#[tokio::test]
async fn billed_records_are_locked_even_with_direct_sql() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    let billed = service::time_entries(&ctx, Some("P001"), false).await.unwrap();
    let locked = billed.iter().find(|t| t.bill_no.is_some()).unwrap();
    assert!(sqlx::query("UPDATE svc_time_entries SET quantity = 1 WHERE id = ?").bind(locked.id).execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM svc_time_entries WHERE id = ?").bind(locked.id).execute(&ctx.pool).await.is_err());
    assert!(service::delete_time(&ctx, locked.id).await.is_err());
    assert!(sqlx::query("UPDATE svc_invoices SET net = 1").execute(&ctx.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM svc_costs").execute(&ctx.pool).await.is_err());

    // 未請款的工時可以刪除重登
    let open = billed.iter().find(|t| t.bill_no.is_none()).unwrap();
    service::delete_time(&ctx, open.id).await.unwrap();

    // 同一批工時不能重複請款
    let again = service::bill(
        &ctx,
        &BillInput { project: "P001".into(), date: d("2026-04-15"), invoice_no: None, invoice_format: None, credit_days: None },
    )
    .await;
    assert!(again.is_err());
}

#[tokio::test]
async fn module_works_through_generic_interface_and_survives_switching() {
    let ctx = setup().await;
    simulate_april(&ctx).await;
    // 透過通用指令介面（與 HTTP /api/m/services/... 相同）
    let out = ServicesModule.handle(&ctx, "projects.report", json!({})).await.unwrap();
    let erp_module_api::Output::Json(v) = out else { panic!("expected json") };
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert!(ServicesModule.handle(&ctx, "nope", json!({})).await.is_err());

    // 切換到買賣業再切回服務業，資料與帳務都保留
    activate(&ctx, &TradingModule).await.unwrap();
    assert_eq!(settings::get(&ctx.pool, "industry").await.unwrap().as_deref(), Some("trading"));
    activate(&ctx, &ServicesModule).await.unwrap();
    assert_eq!(settings::get(&ctx.pool, "industry").await.unwrap().as_deref(), Some("services"));
    assert_eq!(service::invoices(&ctx).await.unwrap().len(), 2);
    assert_eq!(gl(&ctx, "4601").await, y(30_750));
    // 兩個模組的資料表並存
    let n: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT module) FROM module_migrations WHERE module IN ('trading','services')").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(n, 2);
}

#[tokio::test]
async fn service_invoices_and_costs_go_into_401() {
    use erp_module_api::{IndustryModule, Output};
    use serde_json::json;
    let ctx = setup().await;
    simulate_april(&ctx).await;
    erp_core::settings::set(&ctx.pool, "company_tax_id", "22099131").await.unwrap();
    erp_core::settings::set(&ctx.pool, "tax_registration_no", "123456789").await.unwrap();
    let Output::Json(rep) = ServicesModule.handle(&ctx, "vat.report", json!({"period": "2026-03", "carry_forward": "0"})).await.unwrap() else { panic!() };
    let s = &rep["summary"];
    // 兩張請款發票：銷售額 30,750、銷項稅額 1,538；三筆成本進項稅額 600
    assert_eq!(s["sales_taxable"], y(30_750));
    assert_eq!(s["output_tax"], y(1_538));
    assert_eq!(s["purchase_tax_deductible"], y(600));
    assert_eq!(s["tax_payable"], y(938));
    assert_eq!(rep["lines"].as_array().unwrap().len(), 5);
    let Output::File { bytes, .. } = ServicesModule.handle(&ctx, "vat.media", json!({"period": "2026-03"})).await.unwrap() else { panic!() };
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(text.lines().count(), 5);
    assert!(text.lines().all(|l| l.len() == 81));
    assert!(text.lines().any(|l| l.starts_with("31") && l.contains("QA10000001")));
}

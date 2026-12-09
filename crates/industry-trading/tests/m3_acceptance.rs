//! M3 通過條件：一個月的模擬進銷存資料，庫存與總帳餘額一致，401 金額與發票明細一致。
//!
//! 2026 年 3 月模擬資料與手算結果（單位：元）：
//! 1. 03/01 賒購 V001：A 100×200、B 50×100，未稅 25,000，稅 1,250
//! 2. 03/03 現購 V002：A 50×230，未稅 11,500，稅 575 → A 平均成本 (20,000+11,500)/150 = 210
//! 3. 03/05 賒銷 C001（三聯式 31）：A 60×350、B 20×180，未稅 24,600，稅 1,230；成本 A 12,600、B 2,000
//! 4. 03/10 零售現銷（35）：A 10×400，未稅 4,000，稅 200；成本 2,100
//! 5. 03/12 C001 銷貨退回（33）：A 5×350，未稅 1,750，稅 88（87.5 四捨五入）；成本回存 1,050
//! 6. 03/15 退回 V001（23）：B 10×100，未稅 1,000，稅 50
//! 7. 03/20 C001 收款 10,000；8. 03/25 付清 V001 25,200
//!
//! 庫存：A 85 個、成本 17,850；B 20 個、成本 2,000；合計 19,850 = 總帳商品存貨。
//! 401：應稅銷售額 28,600、銷項稅額 1,430、銷貨退回 1,750／稅 88；
//!      可扣抵進貨 36,500／稅 1,825、進貨退出 1,000／稅 50；
//!      銷項稅額淨額 1,342、進項稅額淨額 1,775 → 應納 0、留抵 433。
//! 應收：25,830 − 1,838 − 10,000 = 13,992；應付：26,250 − 1,050 − 25,200 = 0。

use chrono::NaiveDate;
use erp_core::arap::{Counterparty, DocKind, NewSettlement};
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::{reports, settings, Money};
use erp_industry_trading::documents::{self, Kind, NewLine, NewTradeDoc};
use erp_industry_trading::{products, vat, TradingModule};
use erp_module_api::{activate, IndustryModule, ModuleContext};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}
fn y(v: i64) -> i64 {
    v * MINOR_UNIT_SCALE
}

fn doc(kind: Kind, date: &str, cp: Option<&str>, payment: &str, lines: &[(&str, i64, i64)]) -> NewTradeDoc {
    NewTradeDoc {
        kind,
        date: d(date),
        counterparty_code: cp.map(Into::into),
        payment: payment.into(),
        cash_account_code: None,
        credit_days: None,
        ref_doc_no: None,
        invoice_no: None,
        invoice_format: None,
        tax_type: None,
        deduction_code: None,
        tax: None,
        lines: lines.iter().map(|(sku, q, p)| NewLine { sku: sku.to_string(), qty: *q, unit_price: y(*p) }).collect(),
        memo: None,
    }
}

async fn setup() -> ModuleContext {
    let pool = erp_core::db::open_in_memory().await.unwrap();
    let ctx = ModuleContext::new(pool);
    activate(&ctx, &TradingModule).await.unwrap();
    settings::set(&ctx.pool, "company_tax_id", "22099131").await.unwrap();
    settings::set(&ctx.pool, "tax_registration_no", "123456789").await.unwrap();
    for (code, name, tax_id, kind) in [
        ("C001", "大安商行", Some("12345670"), "customer"),
        ("V001", "信義批發", Some("53100783"), "vendor"),
        ("V002", "松山貿易", Some("87654322"), "vendor"),
    ] {
        ctx.arap
            .create_counterparty(&Counterparty { id: 0, code: code.into(), name: name.into(), tax_id: tax_id.map(Into::into), kind: kind.into() })
            .await
            .unwrap();
    }
    for (sku, name) in [("A", "商品 A"), ("B", "商品 B")] {
        products::create(&ctx, &serde_json::from_value(serde_json::json!({"sku": sku, "name": name})).unwrap()).await.unwrap();
    }
    ctx
}

async fn simulate_march(ctx: &ModuleContext) {
    let mut p1 = doc(Kind::Purchase, "2026-03-01", Some("V001"), "credit", &[("A", 100, 200), ("B", 50, 100)]);
    p1.invoice_no = Some("AB00000001".into());
    let p1 = documents::create(ctx, &p1).await.unwrap();

    let mut p2 = doc(Kind::Purchase, "2026-03-03", Some("V002"), "cash", &[("A", 50, 230)]);
    p2.invoice_no = Some("AB00000002".into());
    p2.cash_account_code = Some("1103".into());
    documents::create(ctx, &p2).await.unwrap();

    let mut s1 = doc(Kind::Sale, "2026-03-05", Some("C001"), "credit", &[("A", 60, 350), ("B", 20, 180)]);
    s1.invoice_no = Some("ZZ10000001".into());
    let s1 = documents::create(ctx, &s1).await.unwrap();

    let mut s2 = doc(Kind::Sale, "2026-03-10", None, "cash", &[("A", 10, 400)]);
    s2.invoice_no = Some("ZZ10000002".into());
    documents::create(ctx, &s2).await.unwrap();

    let mut sr = doc(Kind::SalesReturn, "2026-03-12", Some("C001"), "credit", &[("A", 5, 350)]);
    sr.ref_doc_no = Some(s1.clone());
    documents::create(ctx, &sr).await.unwrap();

    let mut pr = doc(Kind::PurchaseReturn, "2026-03-15", Some("V001"), "credit", &[("B", 10, 100)]);
    pr.ref_doc_no = Some(p1.clone());
    documents::create(ctx, &pr).await.unwrap();

    let ar_no = documents::get(ctx, &s1).await.unwrap().0.arap_doc_no.unwrap();
    ctx.arap
        .settle(&NewSettlement { doc_no: ar_no, settle_date: d("2026-03-20"), amount: Money(y(10_000)), cash_account_code: "1103".into() })
        .await
        .unwrap();
    let ap_no = documents::get(ctx, &p1).await.unwrap().0.arap_doc_no.unwrap();
    ctx.arap
        .settle(&NewSettlement { doc_no: ap_no, settle_date: d("2026-03-25"), amount: Money(y(25_200)), cash_account_code: "1103".into() })
        .await
        .unwrap();
}

async fn gl(ctx: &ModuleContext, code: &str) -> i64 {
    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-03-31"), &None).await.unwrap();
    tb.lines.iter().find(|l| l.code == code).map(|l| l.closing.0).unwrap_or(0)
}

#[tokio::test]
async fn inventory_equals_general_ledger() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    let ps = products::list(&ctx).await.unwrap();
    let a = ps.iter().find(|p| p.sku == "A").unwrap();
    let b = ps.iter().find(|p| p.sku == "B").unwrap();
    assert_eq!((a.stock_qty, a.stock_cost), (85, y(17_850)));
    assert_eq!((b.stock_qty, b.stock_cost), (20, y(2_000)));
    let stock: i64 = ps.iter().map(|p| p.stock_cost).sum();
    assert_eq!(stock, y(19_850));
    assert_eq!(gl(&ctx, "1301").await, stock, "庫存成本必須等於總帳商品存貨");

    // 銷貨成本 = 12,600 + 2,000 + 2,100 − 1,050
    assert_eq!(gl(&ctx, "5101").await, y(15_650));
    // 應收應付與總帳一致
    assert_eq!(gl(&ctx, "1171").await, y(13_992));
    let open_ar: i64 = ctx.arap.documents(DocKind::Receivable, true).await.unwrap().iter().map(|x| x.open.0).sum();
    assert_eq!(open_ar, y(13_992));
    assert_eq!(gl(&ctx, "2171").await, 0);
    assert!(ctx.arap.documents(DocKind::Payable, true).await.unwrap().is_empty());
    // 試算平衡
    let tb = reports::trial_balance(&ctx.pool, d("2026-01-01"), d("2026-03-31"), &None).await.unwrap();
    assert_eq!(tb.total_closing_debit, tb.total_closing_credit);
}

#[tokio::test]
async fn vat_401_matches_invoice_details() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    let rep = vat::report(&ctx, "2026-03", 0).await.unwrap();
    let s = &rep.summary;
    assert_eq!(rep.lines.len(), 6);
    assert_eq!(s.sales_taxable, y(28_600));
    assert_eq!(s.output_tax, y(1_430));
    assert_eq!((s.sales_returns, s.sales_return_tax), (y(1_750), y(88)));
    assert_eq!((s.purchases_deductible, s.purchase_tax_deductible), (y(36_500), y(1_825)));
    assert_eq!((s.purchase_returns, s.purchase_return_tax), (y(1_000), y(50)));
    assert_eq!(s.net_output_tax, y(1_342));
    assert_eq!(s.net_input_tax, y(1_775));
    assert_eq!((s.tax_payable, s.carry_forward_out), (0, y(433)));

    // 401 每個欄位都等於發票明細加總
    let sum = |fmts: &[&str], f: fn(&vat::VatLine) -> i64| rep.lines.iter().filter(|l| fmts.contains(&l.format.as_str())).map(f).sum::<i64>();
    assert_eq!(s.sales_taxable, sum(&["31", "32", "35"], |l| l.net));
    assert_eq!(s.output_tax, sum(&["31", "32", "35"], |l| l.tax));
    assert_eq!(s.purchase_tax_deductible, sum(&["21", "22", "25"], |l| l.tax));
    assert_eq!(s.purchase_return_tax, sum(&["23", "24"], |l| l.tax));

    // 銷項稅額與總帳一致：2204 貸餘 = 1,430 − 88
    assert_eq!(gl(&ctx, "2204").await, s.net_output_tax);
    assert_eq!(gl(&ctx, "1414").await, s.net_input_tax);

    // 退貨記錄原發票號碼，統編正確
    let sr = rep.lines.iter().find(|l| l.format == "33").unwrap();
    assert_eq!(sr.invoice_no, "ZZ10000001");
    assert_eq!((sr.buyer_tax_id.as_str(), sr.seller_tax_id.as_str()), ("12345670", "22099131"));
    let retail = rep.lines.iter().find(|l| l.format == "35").unwrap();
    assert_eq!(retail.buyer_tax_id, "");
}

#[tokio::test]
async fn vat_media_file_matches_report() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    let rep = vat::report(&ctx, "2026-03", 0).await.unwrap();
    let (name, bytes) = vat::media_file(&ctx, "2026-03").await.unwrap();
    assert_eq!(name, "22099131.TXT");
    let text = String::from_utf8(bytes).unwrap();
    let recs: Vec<&str> = text.split("\r\n").filter(|l| !l.is_empty()).collect();
    assert_eq!(recs.len(), rep.lines.len());
    let mut sums = std::collections::HashMap::<String, (i64, i64)>::new();
    for (i, r) in recs.iter().enumerate() {
        assert_eq!(r.len(), 81, "第 {} 筆長度", i + 1);
        assert_eq!(&r[2..11], "123456789");
        assert_eq!(r[11..18].parse::<usize>().unwrap(), i + 1);
        assert_eq!(&r[18..23], "11503", "民國 115 年 3 月");
        let e = sums.entry(r[0..2].to_string()).or_default();
        e.0 += r[49..61].parse::<i64>().unwrap();
        e.1 += r[62..72].parse::<i64>().unwrap();
    }
    let s = &rep.summary;
    let media = |f: &str| sums.get(f).copied().unwrap_or_default();
    assert_eq!((media("31").0 + media("35").0) * MINOR_UNIT_SCALE, s.sales_taxable);
    assert_eq!((media("31").1 + media("35").1) * MINOR_UNIT_SCALE, s.output_tax);
    assert_eq!(media("33").1 * MINOR_UNIT_SCALE, s.sales_return_tax);
    assert_eq!(media("21").0 * MINOR_UNIT_SCALE, s.purchases_deductible);
    assert_eq!(media("23").1 * MINOR_UNIT_SCALE, s.purchase_return_tax);
    // 進項記錄：買受人為本公司、銷售人為廠商、扣抵代號 1
    let p = recs.iter().find(|r| r.starts_with("21")).unwrap();
    assert_eq!(&p[23..31], "22099131");
    assert_eq!(&p[31..39], "53100783");
    assert_eq!(&p[72..73], "1");
}

#[tokio::test]
async fn invalid_operations_rejected() {
    let ctx = setup().await;
    simulate_march(&ctx).await;
    // 庫存不足
    let mut x = doc(Kind::Sale, "2026-03-28", None, "cash", &[("B", 100, 180)]);
    x.invoice_no = Some("ZZ10000009".into());
    assert!(documents::create(&ctx, &x).await.is_err());
    // 補登更早日期
    let mut x = doc(Kind::Sale, "2026-03-02", None, "cash", &[("A", 1, 400)]);
    x.invoice_no = Some("ZZ10000010".into());
    assert!(documents::create(&ctx, &x).await.is_err());
    // 發票號碼重複
    let mut x = doc(Kind::Sale, "2026-03-28", None, "cash", &[("A", 1, 400)]);
    x.invoice_no = Some("ZZ10000001".into());
    assert!(documents::create(&ctx, &x).await.is_err());
    // 發票號碼格式錯誤
    x.invoice_no = Some("Z123".into());
    assert!(documents::create(&ctx, &x).await.is_err());
    // 退貨超過原單可退數量（原進 B 50、已退 10）
    let p1 = documents::list(&ctx, Some("purchase"), None, None).await.unwrap().into_iter().find(|d| d.payment == "credit").unwrap();
    let mut x = doc(Kind::PurchaseReturn, "2026-03-28", Some("V001"), "cash", &[("B", 41, 100)]);
    x.ref_doc_no = Some(p1.doc_no);
    assert!(documents::create(&ctx, &x).await.is_err());
    // 賒銷沒有客戶
    let mut x = doc(Kind::Sale, "2026-03-28", None, "credit", &[("A", 1, 400)]);
    x.invoice_no = Some("ZZ10000011".into());
    assert!(documents::create(&ctx, &x).await.is_err());
    // 失敗的單據不能留下任何痕跡
    let ps = products::list(&ctx).await.unwrap();
    assert_eq!(ps.iter().find(|p| p.sku == "B").unwrap().stock_qty, 20);
    assert_eq!(ps.iter().map(|p| p.stock_cost).sum::<i64>(), gl(&ctx, "1301").await);
    // 直接下 SQL 竄改單據或庫存異動都被擋
    for q in [
        "UPDATE trd_documents SET total = 1",
        "DELETE FROM trd_documents",
        "UPDATE trd_document_lines SET qty = 1",
        "UPDATE trd_stock_moves SET balance_cost = 0",
        "DELETE FROM trd_stock_moves",
        "INSERT INTO trd_stock_moves (product_id, document_id, move_date, qty, cost_amount, balance_qty, balance_cost) VALUES (1, 1, '2026-03-31', 1, 0, 999, 0)",
    ] {
        assert!(sqlx::query(q).execute(&ctx.pool).await.is_err(), "應該被擋下：{q}");
    }
}

#[tokio::test]
async fn module_activation_is_idempotent_and_menu_available() {
    let ctx = setup().await;
    activate(&ctx, &TradingModule).await.unwrap();
    assert_eq!(settings::get(&ctx.pool, "industry").await.unwrap().as_deref(), Some("trading"));
    assert_eq!(TradingModule.menu().len(), 3);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM module_migrations WHERE module = 'trading'").fetch_one(&ctx.pool).await.unwrap();
    assert_eq!(n, TradingModule.migrations().len() as i64, "重複啟用不會重跑 migration");
}

#[test]
fn tax_id_checksum() {
    assert!(erp_core::arap::valid_tax_id("22099131"));
    assert!(!erp_core::arap::valid_tax_id("22099132"));
    assert!(!erp_core::arap::valid_tax_id("1234567"));
}

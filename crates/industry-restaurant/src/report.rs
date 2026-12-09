//! 營業分析與營業稅彙總。

use chrono::{Datelike, Months, NaiveDate};
use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ItemSales {
    pub code: String,
    pub name: String,
    pub category: String,
    pub qty: i64,
    /// 含稅營收
    pub amount: i64,
    /// 依食譜扣料的食材成本
    pub cost: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PaymentSum {
    pub method: String,
    pub name: String,
    pub amount: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub days: i64,
    pub gross: i64,
    pub net: i64,
    pub tax: i64,
    /// 依食譜扣料的成本
    pub recipe_cost: i64,
    /// 盤點差異（盤損為正）
    pub count_loss: i64,
    /// 食材成本率（萬分比）＝（扣料成本＋盤損）÷ 未稅營收
    pub food_cost_rate_bp: i64,
    pub items: Vec<ItemSales>,
    pub payments: Vec<PaymentSum>,
    /// 各付款方式尚未撥款的餘額
    pub unsettled: Vec<PaymentSum>,
}

pub async fn analysis(ctx: &ModuleContext, from: NaiveDate, to: NaiveDate) -> ModuleResult<Analysis> {
    let (f, t) = (from.to_string(), to.to_string());
    let (days, gross, net, tax, recipe_cost): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(DISTINCT sale_date), COALESCE(SUM(gross),0), COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COALESCE(SUM(cost_total),0)
         FROM rst_daily_sales WHERE sale_date BETWEEN ? AND ?",
    )
    .bind(&f)
    .bind(&t)
    .fetch_one(&ctx.pool)
    .await?;
    let count_loss: i64 = -sqlx::query_scalar::<_, i64>("SELECT COALESCE(SUM(variance),0) FROM rst_counts WHERE count_date BETWEEN ? AND ?")
        .bind(&f)
        .bind(&t)
        .fetch_one(&ctx.pool)
        .await?;
    let items = sqlx::query_as(
        "SELECT m.code, m.name, m.category, SUM(i.qty) AS qty, SUM(i.amount) AS amount, SUM(i.cost) AS cost
         FROM rst_daily_sale_items i JOIN rst_daily_sales s ON s.id = i.sale_id JOIN rst_menu_items m ON m.id = i.menu_item_id
         WHERE s.sale_date BETWEEN ? AND ? GROUP BY m.id ORDER BY amount DESC",
    )
    .bind(&f)
    .bind(&t)
    .fetch_all(&ctx.pool)
    .await?;
    let payments = sqlx::query_as(
        "SELECT p.method_code AS method, m.name, SUM(p.amount) AS amount
         FROM rst_daily_sale_payments p JOIN rst_daily_sales s ON s.id = p.sale_id JOIN rst_payment_methods m ON m.code = p.method_code
         WHERE s.sale_date BETWEEN ? AND ? GROUP BY p.method_code ORDER BY m.sort",
    )
    .bind(&f)
    .bind(&t)
    .fetch_all(&ctx.pool)
    .await?;
    let unsettled = sqlx::query_as(
        "SELECT m.code AS method, m.name, COALESCE((SELECT SUM(l.debit - l.credit) FROM posted_lines l WHERE l.account_id = r.account_id), 0) AS amount
         FROM rst_payment_methods m JOIN account_roles r ON r.role = m.account_role WHERE m.account_role <> 'cash' ORDER BY m.sort",
    )
    .fetch_all(&ctx.pool)
    .await?;
    Ok(Analysis {
        from,
        to,
        days,
        gross,
        net,
        tax,
        recipe_cost,
        count_loss,
        food_cost_rate_bp: if net > 0 { (recipe_cost + count_loss) * 10_000 / net } else { 0 },
        items,
        payments,
        unsettled,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct VatSummary {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub mode: String,
    pub sales_net: i64,
    pub output_tax: i64,
    pub invoice_count: i64,
    pub purchases_deductible: i64,
    pub input_tax: i64,
    /// 正數為應納，負數為留抵
    pub payable: i64,
}

/// 兩個月一期的營業稅彙總（餐飲業的發票明細由電子發票平台申報，這裡只算金額）。
pub async fn vat_summary(ctx: &ModuleContext, start: &str) -> ModuleResult<VatSummary> {
    let from = NaiveDate::parse_from_str(&format!("{start}-01"), "%Y-%m-%d").map_err(|_| ModuleError::invalid("期別格式應為 YYYY-MM"))?;
    if from.month() % 2 == 0 {
        return Err(ModuleError::invalid("營業稅期別從單數月開始，例如 2026-01"));
    }
    let to = from.checked_add_months(Months::new(2)).unwrap().pred_opt().unwrap();
    let (f, t) = (from.to_string(), to.to_string());
    let mode = erp_core::settings::get(&ctx.pool, "vat_mode").await?.filter(|m| m == "small").unwrap_or_else(|| "general".into());
    let (sales_net, output_tax, invoice_count): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COALESCE(SUM(invoice_count),0) FROM rst_daily_sales WHERE sale_date BETWEEN ? AND ?",
    )
    .bind(&f)
    .bind(&t)
    .fetch_one(&ctx.pool)
    .await?;
    let (purchases_deductible, input_tax): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0) FROM rst_purchases WHERE deductible = 1 AND doc_date BETWEEN ? AND ?",
    )
    .bind(&f)
    .bind(&t)
    .fetch_one(&ctx.pool)
    .await?;
    Ok(VatSummary { from, to, mode, sales_net, output_tax, invoice_count, purchases_deductible, input_tax, payable: output_tax - input_tax })
}

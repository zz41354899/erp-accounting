//! 成本分析：完工工單成本與標準成本比較、製造費用多（少）分攤、存貨與總帳核對、營業稅彙總。

use chrono::{Datelike, Months, NaiveDate};
use erp_core::chart::role_code;
use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::Serialize;

use crate::catalog;
use crate::orders::{self, WorkOrder};

#[derive(Debug, Clone, Serialize)]
pub struct OrderCost {
    #[serde(flatten)]
    pub order: WorkOrder,
    /// 目前標準單位成本
    pub std_unit_cost: Option<i64>,
    /// 實際與標準差異率（萬分比，正數為超過標準）
    pub variance_bp: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Absorption {
    /// 實際直接人工與製造費用（借方發生額）
    pub actual_labor: i64,
    pub actual_overhead: i64,
    /// 依工時分攤進工單的金額
    pub applied_labor: i64,
    pub applied_overhead: i64,
    /// 正數為少分攤（實際大於分攤，計入當期成本），負數為多分攤
    pub under_applied: i64,
    pub hours: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct InventoryCheck {
    pub label: &'static str,
    pub account: String,
    /// 子帳（庫存異動或未完工工單）
    pub detail: i64,
    /// 總帳餘額
    pub ledger: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub completed: Vec<OrderCost>,
    pub completed_total: i64,
    pub open_orders: Vec<WorkOrder>,
    pub wip_total: i64,
    pub absorption: Absorption,
    pub inventory: Vec<InventoryCheck>,
    pub sales_net: i64,
    pub sales_cost: i64,
    /// 毛利率（萬分比）
    pub margin_bp: Option<i64>,
}

async fn activity(ctx: &ModuleContext, role: &str, f: &str, t: &str) -> ModuleResult<i64> {
    let code = role_code(&ctx.pool, role).await?;
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ? AND l.entry_date BETWEEN ? AND ?",
    )
    .bind(code)
    .bind(f)
    .bind(t)
    .fetch_one(&ctx.pool)
    .await?)
}

async fn ledger_balance(ctx: &ModuleContext, role: &str) -> ModuleResult<(String, i64)> {
    let code = role_code(&ctx.pool, role).await?;
    let bal: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ?")
        .bind(&code)
        .fetch_one(&ctx.pool)
        .await?;
    Ok((code, bal))
}

pub async fn analysis(ctx: &ModuleContext, from: NaiveDate, to: NaiveDate) -> ModuleResult<Analysis> {
    if to < from {
        return Err(ModuleError::invalid("結束日不能早於開始日"));
    }
    let (f, t) = (from.to_string(), to.to_string());
    let std: std::collections::HashMap<String, i64> = catalog::std_costs(ctx).await?.into_iter().filter(|s| s.has_bom).map(|s| (s.code, s.total)).collect();
    let completed: Vec<OrderCost> = orders::list(ctx, Some("closed"))
        .await?
        .into_iter()
        .filter(|o| o.closed_date.as_deref().is_some_and(|d| d >= f.as_str() && d <= t.as_str()))
        .map(|o| {
            let s = std.get(&o.product_code).copied();
            let variance_bp = match (o.unit_cost, s) {
                (Some(a), Some(s)) if s > 0 => Some(crate::stock::div_round((a - s) as i128 * 10_000, s as i128)),
                _ => None,
            };
            OrderCost { order: o, std_unit_cost: s, variance_bp }
        })
        .collect();
    let completed_total = completed.iter().map(|c| c.order.total).sum();
    let open_orders = orders::list(ctx, Some("open")).await?;
    let wip_total = open_orders.iter().map(|o| o.total).sum();

    let hours: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(hours), 0) FROM mfg_wo_costs WHERE kind = 'labor' AND event_date BETWEEN ? AND ?")
        .bind(&f)
        .bind(&t)
        .fetch_one(&ctx.pool)
        .await?;
    let actual_labor = activity(ctx, "mfg_direct_labor", &f, &t).await?;
    let actual_overhead = activity(ctx, "mfg_overhead", &f, &t).await?;
    let applied_labor = -activity(ctx, "mfg_labor_applied", &f, &t).await?;
    let applied_overhead = -activity(ctx, "mfg_overhead_applied", &f, &t).await?;
    let absorption = Absorption {
        actual_labor,
        actual_overhead,
        applied_labor,
        applied_overhead,
        under_applied: actual_labor + actual_overhead - applied_labor - applied_overhead,
        hours: hours as f64 / 1000.0,
    };

    let mut inventory = Vec::new();
    for (label, role, kind) in [("原料", "mfg_material", "material"), ("製成品", "mfg_finished", "finished")] {
        let detail: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(m.balance_cost), 0) FROM mfg_items i JOIN mfg_stock_moves m ON m.id = (SELECT MAX(id) FROM mfg_stock_moves WHERE item_id = i.id) WHERE i.kind = ?",
        )
        .bind(kind)
        .fetch_one(&ctx.pool)
        .await?;
        let (account, ledger) = ledger_balance(ctx, role).await?;
        inventory.push(InventoryCheck { label, account, detail, ledger });
    }
    let (account, ledger) = ledger_balance(ctx, "mfg_wip").await?;
    inventory.push(InventoryCheck { label: "在製品", account, detail: wip_total, ledger });

    let (sales_net, sales_cost): (i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(net), 0), COALESCE(SUM(cost_total), 0) FROM mfg_sales WHERE doc_date BETWEEN ? AND ?")
            .bind(&f)
            .bind(&t)
            .fetch_one(&ctx.pool)
            .await?;
    let margin_bp = (sales_net > 0).then(|| crate::stock::div_round((sales_net - sales_cost) as i128 * 10_000, sales_net as i128));
    Ok(Analysis { from, to, completed, completed_total, open_orders, wip_total, absorption, inventory, sales_net, sales_cost, margin_bp })
}

#[derive(Debug, Clone, Serialize)]
pub struct VatSummary {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sales_net: i64,
    pub output_tax: i64,
    pub invoice_count: i64,
    pub purchases_deductible: i64,
    pub input_tax: i64,
    /// 正數為應納，負數為留抵
    pub payable: i64,
}

/// 兩個月一期的營業稅彙總（只算金額，401 媒體檔目前只有買賣業模組產生）。
pub async fn vat_summary(ctx: &ModuleContext, start: &str) -> ModuleResult<VatSummary> {
    let from = NaiveDate::parse_from_str(&format!("{start}-01"), "%Y-%m-%d").map_err(|_| ModuleError::invalid("期別格式應為 YYYY-MM"))?;
    if from.month() % 2 == 0 {
        return Err(ModuleError::invalid("營業稅期別從單數月開始，例如 2026-01"));
    }
    let to = from.checked_add_months(Months::new(2)).unwrap().pred_opt().unwrap();
    let (f, t) = (from.to_string(), to.to_string());
    let (sales_net, output_tax, invoice_count): (i64, i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0), COUNT(invoice_no) FROM mfg_sales WHERE doc_date BETWEEN ? AND ?")
            .bind(&f)
            .bind(&t)
            .fetch_one(&ctx.pool)
            .await?;
    let (purchases_deductible, input_tax): (i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0) FROM mfg_purchases WHERE deductible = 1 AND doc_date BETWEEN ? AND ?")
            .bind(&f)
            .bind(&t)
            .fetch_one(&ctx.pool)
            .await?;
    Ok(VatSummary { from, to, sales_net, output_tax, invoice_count, purchases_deductible, input_tax, payable: output_tax - input_tax })
}

//! 工程損益總表與營業稅彙總。

use chrono::{Datelike, Months, NaiveDate};
use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::Serialize;

use crate::projects;

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub code: String,
    pub name: String,
    pub customer_name: String,
    pub status: String,
    pub contract_amount: i64,
    pub est_cost: i64,
    /// 預估毛利率（萬分比）
    pub est_margin_bp: Option<i64>,
    pub cum_cost: i64,
    /// 最近一次認列
    pub last_as_of: Option<String>,
    pub pct_bp: i64,
    pub recognized: i64,
    pub recognized_cost: i64,
    pub billed: i64,
    /// 正數為合約資產（已認列多於已估驗），負數為合約負債
    pub contract_position: i64,
    pub retention_held: i64,
    pub provision: i64,
    /// 最近一次認列後又有新成本，需要重新認列
    pub stale: bool,
    pub over_estimate: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub projects: Vec<ProjectSummary>,
    pub backlog: i64,
    pub recognized: i64,
    pub contract_asset: i64,
    pub contract_liability: i64,
    pub retention_held: i64,
}

pub async fn overview(ctx: &ModuleContext) -> ModuleResult<Overview> {
    let rows = projects::list(ctx).await?;
    let mut out = Vec::new();
    for p in rows {
        let last: Option<(String, i64, i64, i64)> =
            sqlx::query_as("SELECT as_of, cum_cost, cum_billed, provision FROM con_recognitions WHERE project_id = ? ORDER BY id DESC LIMIT 1")
                .bind(p.id)
                .fetch_optional(&ctx.pool)
                .await?;
        let (last_as_of, recognized_cost, provision) = match &last {
            Some((d, c, _, v)) => (Some(d.clone()), *c, *v),
            None => (None, 0, 0),
        };
        out.push(ProjectSummary {
            est_margin_bp: (p.contract_amount > 0 && p.est_cost > 0)
                .then(|| crate::util::div_round((p.contract_amount - p.est_cost) as i128 * 10_000, p.contract_amount as i128)),
            stale: p.status == "active" && p.cum_cost != recognized_cost,
            over_estimate: p.status == "active" && p.cum_cost > p.est_cost,
            contract_position: p.recognized - p.billed,
            code: p.code,
            name: p.name,
            customer_name: p.customer_name,
            status: p.status,
            contract_amount: p.contract_amount,
            est_cost: p.est_cost,
            cum_cost: p.cum_cost,
            last_as_of,
            pct_bp: p.pct_bp,
            recognized: p.recognized,
            recognized_cost,
            billed: p.billed,
            retention_held: p.retention_held,
            provision,
        });
    }
    Ok(Overview {
        backlog: out.iter().filter(|p| p.status == "active").map(|p| p.contract_amount - p.recognized).sum(),
        recognized: out.iter().map(|p| p.recognized).sum(),
        contract_asset: out.iter().map(|p| p.contract_position.max(0)).sum(),
        contract_liability: out.iter().map(|p| (-p.contract_position).max(0)).sum(),
        retention_held: out.iter().map(|p| p.retention_held).sum(),
        projects: out,
    })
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
    pub payable: i64,
}

/// 兩個月一期的營業稅彙總（估驗發票與可扣抵的工程成本）。
pub async fn vat_summary(ctx: &ModuleContext, start: &str) -> ModuleResult<VatSummary> {
    let from = NaiveDate::parse_from_str(&format!("{start}-01"), "%Y-%m-%d").map_err(|_| ModuleError::invalid("期別格式應為 YYYY-MM"))?;
    if from.month() % 2 == 0 {
        return Err(ModuleError::invalid("營業稅期別從單數月開始，例如 2026-01"));
    }
    let to = from.checked_add_months(Months::new(2)).unwrap().pred_opt().unwrap();
    let (f, t) = (from.to_string(), to.to_string());
    let (sales_net, output_tax, invoice_count): (i64, i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(amount),0), COALESCE(SUM(tax),0), COUNT(invoice_no) FROM con_billings WHERE bill_date BETWEEN ? AND ?")
            .bind(&f)
            .bind(&t)
            .fetch_one(&ctx.pool)
            .await?;
    let (purchases_deductible, input_tax): (i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(net),0), COALESCE(SUM(tax),0) FROM con_costs WHERE deductible = 1 AND cost_date BETWEEN ? AND ?")
            .bind(&f)
            .bind(&t)
            .fetch_one(&ctx.pool)
            .await?;
    Ok(VatSummary { from, to, sales_net, output_tax, invoice_count, purchases_deductible, input_tax, payable: output_tax - input_tax })
}

//! 營建業的 401 發票明細：估驗發票（業主有統編用 31，否則 32）與可扣抵的工程成本（21）。

use chrono::NaiveDate;
use erp_module_api::vat401::VatLine;
use erp_module_api::{ModuleContext, ModuleResult};

pub async fn lines(ctx: &ModuleContext, from: NaiveDate, to: NaiveDate) -> ModuleResult<Vec<VatLine>> {
    let own = erp_core::settings::get(&ctx.pool, "company_tax_id").await?.unwrap_or_default();
    Ok(sqlx::query_as(
        "SELECT b.bill_no AS doc_no, 'sale' AS kind, CASE WHEN COALESCE(c.tax_id, '') <> '' THEN '31' ELSE '32' END AS format,
                COALESCE(b.invoice_no, '') AS invoice_no, b.bill_date AS date, COALESCE(c.tax_id, '') AS buyer_tax_id, ?3 AS seller_tax_id,
                b.amount AS net, b.tax, '1' AS tax_type, NULL AS deduction_code
         FROM con_billings b JOIN con_projects p ON p.id = b.project_id JOIN counterparties c ON c.id = p.customer_id
         WHERE b.bill_date BETWEEN ?1 AND ?2
         UNION ALL
         SELECT k.doc_no, 'purchase', '21', COALESCE(k.invoice_no, ''), k.cost_date, ?3, COALESCE(c.tax_id, ''), k.net, k.tax, '1', '1'
         FROM con_costs k LEFT JOIN counterparties c ON c.id = k.counterparty_id
         WHERE k.cost_date BETWEEN ?1 AND ?2 AND k.deductible = 1
         ORDER BY format, date, doc_no",
    )
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(&own)
    .fetch_all(&ctx.pool)
    .await?)
}

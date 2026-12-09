//! 服務業的 401 發票明細：請款發票（銷項）與有發票的專案成本（進項）。

use chrono::NaiveDate;
use erp_module_api::vat401::VatLine;
use erp_module_api::{ModuleContext, ModuleResult};

pub async fn lines(ctx: &ModuleContext, from: NaiveDate, to: NaiveDate) -> ModuleResult<Vec<VatLine>> {
    let own = erp_core::settings::get(&ctx.pool, "company_tax_id").await?.unwrap_or_default();
    Ok(sqlx::query_as(
        "SELECT i.bill_no AS doc_no, 'sale' AS kind, i.invoice_format AS format, COALESCE(i.invoice_no, '') AS invoice_no, i.bill_date AS date,
                COALESCE(c.tax_id, '') AS buyer_tax_id, ?3 AS seller_tax_id, i.net, i.tax, '1' AS tax_type, NULL AS deduction_code
         FROM svc_invoices i JOIN svc_projects p ON p.id = i.project_id JOIN counterparties c ON c.id = p.counterparty_id
         WHERE i.bill_date BETWEEN ?1 AND ?2
         UNION ALL
         SELECT 'SC-' || k.id, 'purchase', '21', COALESCE(k.invoice_no, ''), k.cost_date, ?3, COALESCE(c.tax_id, ''), k.net, k.tax, '1', '1'
         FROM svc_costs k LEFT JOIN counterparties c ON c.id = k.counterparty_id
         WHERE k.cost_date BETWEEN ?1 AND ?2 AND k.tax > 0
         ORDER BY format, date, doc_no",
    )
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(&own)
    .fetch_all(&ctx.pool)
    .await?)
}

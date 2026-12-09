//! 製造業的 401 發票明細：銷貨發票（買方有統編用三聯式 31，否則二聯式 32）與可扣抵的原料進貨（21）。

use chrono::NaiveDate;
use erp_module_api::vat401::VatLine;
use erp_module_api::{ModuleContext, ModuleResult};

pub async fn lines(ctx: &ModuleContext, from: NaiveDate, to: NaiveDate) -> ModuleResult<Vec<VatLine>> {
    let own = erp_core::settings::get(&ctx.pool, "company_tax_id").await?.unwrap_or_default();
    Ok(sqlx::query_as(
        "SELECT s.doc_no, 'sale' AS kind, CASE WHEN COALESCE(c.tax_id, '') <> '' THEN '31' ELSE '32' END AS format, COALESCE(s.invoice_no, '') AS invoice_no,
                s.doc_date AS date, COALESCE(c.tax_id, '') AS buyer_tax_id, ?3 AS seller_tax_id, s.net, s.tax, '1' AS tax_type, NULL AS deduction_code
         FROM mfg_sales s LEFT JOIN counterparties c ON c.id = s.counterparty_id
         WHERE s.doc_date BETWEEN ?1 AND ?2
         UNION ALL
         SELECT p.doc_no, 'purchase', '21', COALESCE(p.invoice_no, ''), p.doc_date, ?3, COALESCE(c.tax_id, ''), p.net, p.tax, '1', '1'
         FROM mfg_purchases p LEFT JOIN counterparties c ON c.id = p.counterparty_id
         WHERE p.doc_date BETWEEN ?1 AND ?2 AND p.deductible = 1
         ORDER BY format, date, doc_no",
    )
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(&own)
    .fetch_all(&ctx.pool)
    .await?)
}

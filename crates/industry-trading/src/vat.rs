//! 營業稅 401 申報資料與媒體檔。
//!
//! 申報期間為雙月（1–2、3–4…月），依發票（單據）日期歸屬。
//! 媒體檔每筆 81 位元組，欄位依序為：格式代號(2)、稅籍編號(9)、流水號(7)、資料所屬年月(5，民國年 3 碼＋月 2 碼)、
//! 買受人統編(8)、銷售人統編(8)、發票字軌號碼(10)、銷售額(12)、課稅別(1)、營業稅額(10)、扣抵代號(1)、
//! 空白(5)、特種稅額稅率(1)、彙加註記(1)、通關方式註記(1)。
//! 欄位定義依財政部「營業人使用媒體申報營業稅」相關規定整理；正式申報前請以財政部公告的附件規格與
//! 申報軟體檢核。

pub use erp_module_api::vat401::{VatLine, VatReport, VatSummary};
use erp_module_api::vat401;
use erp_module_api::{ModuleContext, ModuleResult};

/// 買賣業的發票明細：進貨、銷貨、退回（期初庫存不列入）。
pub async fn lines(ctx: &ModuleContext, start: &str) -> ModuleResult<Vec<VatLine>> {
    let (from, to) = vat401::bounds(start)?;
    let own = erp_core::settings::get(&ctx.pool, "company_tax_id").await?.unwrap_or_default();
    Ok(sqlx::query_as(
        "SELECT d.doc_no, d.kind, d.invoice_format AS format,
                COALESCE(CASE WHEN d.ref_doc_id IS NOT NULL THEN r.invoice_no ELSE d.invoice_no END, '') AS invoice_no,
                d.doc_date AS date,
                CASE WHEN d.kind IN ('sale','sales_return') THEN COALESCE(c.tax_id, '') ELSE ?3 END AS buyer_tax_id,
                CASE WHEN d.kind IN ('sale','sales_return') THEN ?3 ELSE COALESCE(c.tax_id, '') END AS seller_tax_id,
                d.net, d.tax, d.tax_type, d.deduction_code
         FROM trd_documents d
         LEFT JOIN trd_documents r ON r.id = d.ref_doc_id
         LEFT JOIN counterparties c ON c.id = d.counterparty_id
         WHERE d.doc_date >= ?1 AND d.doc_date <= ?2 AND d.is_opening = 0
         ORDER BY d.invoice_format, d.doc_date, d.id",
    )
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(&own)
    .fetch_all(&ctx.pool)
    .await?)
}

pub async fn report(ctx: &ModuleContext, start: &str, carry_forward_in: i64) -> ModuleResult<VatReport> {
    let l = lines(ctx, start).await?;
    vat401::build(ctx, start, carry_forward_in, l).await
}

pub async fn media_file(ctx: &ModuleContext, start: &str) -> ModuleResult<(String, Vec<u8>)> {
    vat401::media_file(ctx, &report(ctx, start, 0).await?).await
}

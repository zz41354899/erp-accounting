//! 營業稅 401 申報：各產業模組共用的彙總與媒體檔產生。模組只要提供發票明細（[`VatLine`]）。
//!
//! 申報期間為雙月（1–2、3–4…月），依發票（單據）日期歸屬。
//! 媒體檔每筆 81 位元組，欄位依序為：格式代號(2)、稅籍編號(9)、流水號(7)、資料所屬年月(5，民國年 3 碼＋月 2 碼)、
//! 買受人統編(8)、銷售人統編(8)、發票字軌號碼(10)、銷售額(12)、課稅別(1)、營業稅額(10)、扣抵代號(1)、
//! 空白(5)、特種稅額稅率(1)、彙加註記(1)、通關方式註記(1)。
//! 欄位定義依財政部「營業人使用媒體申報營業稅」相關規定整理；正式申報前請以財政部公告的附件規格與
//! 申報軟體檢核。

use chrono::{Datelike, Months, NaiveDate};
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::settings;
use serde::Serialize;

use crate::{ModuleContext, ModuleError, ModuleResult};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct VatLine {
    pub doc_no: String,
    pub kind: String,
    pub format: String,
    pub invoice_no: String,
    pub date: String,
    pub buyer_tax_id: String,
    pub seller_tax_id: String,
    pub net: i64,
    pub tax: i64,
    pub tax_type: String,
    pub deduction_code: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct VatSummary {
    /// 銷項：應稅銷售額、零稅率、免稅、銷項稅額（31/32/35）
    pub sales_taxable: i64,
    pub sales_zero_rate: i64,
    pub sales_exempt: i64,
    pub output_tax: i64,
    /// 銷貨退回及折讓（33/34）
    pub sales_returns: i64,
    pub sales_return_tax: i64,
    /// 進項：可扣抵進貨及費用（扣抵代號 1）、固定資產（2），不可扣抵（3、4）
    pub purchases_deductible: i64,
    pub purchase_tax_deductible: i64,
    pub fixed_assets_deductible: i64,
    pub fixed_asset_tax_deductible: i64,
    pub purchases_non_deductible: i64,
    /// 進貨退出及折讓（23/24，只計可扣抵者）
    pub purchase_returns: i64,
    pub purchase_return_tax: i64,
    /// 本期銷項稅額合計、可扣抵進項稅額合計
    pub net_output_tax: i64,
    pub net_input_tax: i64,
    pub carry_forward_in: i64,
    /// 本期應實繳稅額、本期累積留抵稅額
    pub tax_payable: i64,
    pub carry_forward_out: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct VatReport {
    pub period_start: String,
    pub period_end: String,
    pub company_tax_id: String,
    pub lines: Vec<VatLine>,
    pub summary: VatSummary,
}

pub fn bounds(start: &str) -> ModuleResult<(NaiveDate, NaiveDate)> {
    let first = NaiveDate::parse_from_str(&format!("{start}-01"), "%Y-%m-%d").map_err(|_| ModuleError::invalid("期間格式應為 YYYY-MM"))?;
    if first.month() % 2 == 0 {
        return Err(ModuleError::invalid("營業稅為雙月申報，起始月份必須是單數月（1、3、5、7、9、11 月）"));
    }
    let end = first.checked_add_months(Months::new(2)).unwrap().pred_opt().unwrap();
    Ok((first, end))
}

/// 彙總發票明細。
pub fn summarize(lines: &[VatLine], carry_forward_in: i64) -> VatSummary {
    let mut s = VatSummary { carry_forward_in, ..Default::default() };
    for l in lines {
        let deductible = matches!(l.deduction_code.as_deref(), Some("1") | Some("2"));
        match l.format.as_str() {
            "31" | "32" | "35" => match l.tax_type.as_str() {
                "1" => {
                    s.sales_taxable += l.net;
                    s.output_tax += l.tax;
                }
                "2" => s.sales_zero_rate += l.net,
                _ => s.sales_exempt += l.net,
            },
            "33" | "34" => {
                s.sales_returns += l.net;
                s.sales_return_tax += l.tax;
            }
            "21" | "22" | "25" => match l.deduction_code.as_deref() {
                Some("1") => {
                    s.purchases_deductible += l.net;
                    s.purchase_tax_deductible += l.tax;
                }
                Some("2") => {
                    s.fixed_assets_deductible += l.net;
                    s.fixed_asset_tax_deductible += l.tax;
                }
                _ => s.purchases_non_deductible += l.net + l.tax,
            },
            "23" | "24" if deductible => {
                s.purchase_returns += l.net;
                s.purchase_return_tax += l.tax;
            }
            _ => {}
        }
    }
    s.net_output_tax = s.output_tax - s.sales_return_tax;
    s.net_input_tax = s.purchase_tax_deductible + s.fixed_asset_tax_deductible - s.purchase_return_tax;
    let diff = s.net_output_tax - s.net_input_tax - carry_forward_in;
    s.tax_payable = diff.max(0);
    s.carry_forward_out = (-diff).max(0);
    s
}

/// 組成申報資料：期間、公司統編、明細與彙總。
pub async fn build(ctx: &ModuleContext, start: &str, carry_forward_in: i64, lines: Vec<VatLine>) -> ModuleResult<VatReport> {
    let (from, to) = bounds(start)?;
    let own = settings::get(&ctx.pool, "company_tax_id").await?.unwrap_or_default();
    let summary = summarize(&lines, carry_forward_in);
    Ok(VatReport { period_start: from.to_string(), period_end: to.to_string(), company_tax_id: own, lines, summary })
}

fn whole_dollars(v: i64) -> ModuleResult<i64> {
    if v % MINOR_UNIT_SCALE != 0 {
        return Err(ModuleError::invalid("401 媒體檔金額必須是整數元，有單據金額含角分"));
    }
    Ok(v / MINOR_UNIT_SCALE)
}

/// 產生媒體申報檔內容（每筆 81 位元組，CRLF 換行）。
pub async fn media_file(ctx: &ModuleContext, rep: &VatReport) -> ModuleResult<(String, Vec<u8>)> {
    let reg = settings::get(&ctx.pool, "tax_registration_no").await?.unwrap_or_default();
    if reg.len() != 9 || !reg.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ModuleError::invalid("請先在設定填寫 9 位數的稅籍編號"));
    }
    if rep.company_tax_id.len() != 8 {
        return Err(ModuleError::invalid("請先在設定填寫公司統一編號"));
    }
    let mut out = String::new();
    for (i, l) in rep.lines.iter().enumerate() {
        let date = NaiveDate::parse_from_str(&l.date, "%Y-%m-%d").unwrap();
        let roc = format!("{:03}{:02}", date.year() - 1911, date.month());
        let rec = format!(
            "{fmt}{reg}{seq:07}{roc}{buyer:<8}{seller:<8}{inv:<10}{amt:012}{tt}{tax:010}{ded}{blank:5}{special}{sum}{customs}",
            fmt = l.format,
            seq = i + 1,
            buyer = l.buyer_tax_id,
            seller = l.seller_tax_id,
            inv = l.invoice_no,
            amt = whole_dollars(l.net)?,
            tt = l.tax_type,
            tax = whole_dollars(l.tax)?,
            ded = l.deduction_code.as_deref().unwrap_or(" "),
            blank = "",
            special = " ",
            sum = " ",
            customs = " ",
        );
        debug_assert_eq!(rec.len(), 81);
        if rec.len() != 81 {
            return Err(ModuleError::invalid(format!("單據 {} 的媒體檔記錄長度不正確", l.doc_no)));
        }
        out.push_str(&rec);
        out.push_str("\r\n");
    }
    Ok((format!("{}.TXT", rep.company_tax_id), out.into_bytes()))
}

/// 指令輸入的上期留抵稅額（carry_forward，可為數字或字串）
pub fn carry_forward(input: &serde_json::Value) -> i64 {
    input.get("carry_forward").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())).unwrap_or(0)
}

/// 產業模組共用的「vat.report」「vat.media」指令。`lines` 依期間回傳該模組的發票明細。
pub async fn command<F, Fut>(ctx: &ModuleContext, command: &str, input: &serde_json::Value, lines: F) -> ModuleResult<crate::Output>
where
    F: FnOnce(NaiveDate, NaiveDate) -> Fut,
    Fut: std::future::Future<Output = ModuleResult<Vec<VatLine>>>,
{
    let start = crate::arg(input, "period").ok_or_else(|| ModuleError::invalid("缺少 period"))?;
    let (from, to) = bounds(start)?;
    let carry = if command == "vat.media" { 0 } else { carry_forward(input) };
    let rep = build(ctx, start, carry, lines(from, to).await?).await?;
    if command == "vat.media" {
        let (filename, bytes) = media_file(ctx, &rep).await?;
        Ok(crate::Output::File { filename, content_type: "text/plain; charset=us-ascii", bytes })
    } else {
        Ok(rep.into())
    }
}

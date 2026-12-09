//! 報表匯出：把報表轉成表格，再輸出 CSV（含 BOM，Excel 可直接開）或 xlsx。

use axum::http::header;
use axum::response::{IntoResponse, Response};
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::reports::*;
use erp_core::Money;
use rust_xlsxwriter::{Format, Workbook};

pub enum Cell {
    Text(String),
    Money(Money),
    Empty,
}

impl From<&str> for Cell {
    fn from(s: &str) -> Self {
        Cell::Text(s.into())
    }
}
impl From<String> for Cell {
    fn from(s: String) -> Self {
        Cell::Text(s)
    }
}
impl From<Money> for Cell {
    fn from(m: Money) -> Self {
        Cell::Money(m)
    }
}

pub struct Table {
    pub title: String,
    pub subtitle: String,
    pub columns: Vec<&'static str>,
    pub rows: Vec<Vec<Cell>>,
}

fn decimals() -> usize {
    (MINOR_UNIT_SCALE as f64).log10() as usize
}

fn money_str(m: Money) -> String {
    let d = decimals();
    if d == 0 {
        return m.0.to_string();
    }
    let sign = if m.0 < 0 { "-" } else { "" };
    let a = m.0.unsigned_abs();
    let s = MINOR_UNIT_SCALE as u64;
    format!("{sign}{}.{:0width$}", a / s, a % s, width = d)
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl Table {
    pub fn to_csv(&self) -> Vec<u8> {
        let mut out = String::from("\u{feff}");
        out.push_str(&csv_escape(&self.title));
        out.push('\n');
        out.push_str(&csv_escape(&self.subtitle));
        out.push('\n');
        out.push_str(&self.columns.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(","));
        out.push('\n');
        for r in &self.rows {
            let cells: Vec<String> = r
                .iter()
                .map(|c| match c {
                    Cell::Text(s) => csv_escape(s),
                    Cell::Money(m) => money_str(*m),
                    Cell::Empty => String::new(),
                })
                .collect();
            out.push_str(&cells.join(","));
            out.push('\n');
        }
        out.into_bytes()
    }

    pub fn to_xlsx(&self) -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        let bold = Format::new().set_bold();
        let num_fmt = if decimals() == 0 { "#,##0;-#,##0".to_string() } else { format!("#,##0.{};-#,##0.{}", "0".repeat(decimals()), "0".repeat(decimals())) };
        let money = Format::new().set_num_format(&num_fmt);
        ws.write_with_format(0, 0, &self.title, &Format::new().set_bold().set_font_size(14))?;
        ws.write(1, 0, &self.subtitle)?;
        for (i, c) in self.columns.iter().enumerate() {
            ws.write_with_format(3, i as u16, *c, &bold)?;
        }
        for (ri, r) in self.rows.iter().enumerate() {
            let row = 4 + ri as u32;
            for (ci, c) in r.iter().enumerate() {
                match c {
                    Cell::Text(s) => {
                        ws.write(row, ci as u16, s)?;
                    }
                    Cell::Money(m) => {
                        ws.write_number_with_format(row, ci as u16, m.0 as f64 / MINOR_UNIT_SCALE as f64, &money)?;
                    }
                    Cell::Empty => {}
                }
            }
        }
        for i in 0..self.columns.len() {
            ws.set_column_width(i as u16, if i == 1 { 28 } else { 16 })?;
        }
        wb.save_to_buffer()
    }

    pub fn respond(&self, format: &str, filename: &str) -> Response {
        let (body, ctype, ext) = match format {
            "xlsx" => match self.to_xlsx() {
                Ok(b) => (b, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"),
                Err(e) => return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
            },
            _ => (self.to_csv(), "text/csv; charset=utf-8", "csv"),
        };
        // RFC 5987：中文檔名
        let encoded: String = format!("{filename}.{ext}")
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        (
            [
                (header::CONTENT_TYPE, ctype.to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"report.{ext}\"; filename*=UTF-8''{encoded}")),
            ],
            body,
        )
            .into_response()
    }
}

fn dim_note(dim: &Option<String>) -> String {
    dim.as_deref().filter(|d| !d.is_empty()).map(|d| format!("　維度 {d}")).unwrap_or_default()
}

pub fn trial_balance(t: &TrialBalance, company: &str, dim: &Option<String>) -> Table {
    let mut rows: Vec<Vec<Cell>> = t
        .lines
        .iter()
        .map(|l| vec![l.code.clone().into(), l.name.clone().into(), l.opening.into(), l.debit.into(), l.credit.into(), l.closing_debit.into(), l.closing_credit.into()])
        .collect();
    rows.push(vec!["".into(), "合計".into(), Cell::Empty, t.total_debit.into(), t.total_credit.into(), t.total_closing_debit.into(), t.total_closing_credit.into()]);
    Table {
        title: format!("{company} 試算表"),
        subtitle: format!("{} 至 {}{}", t.from, t.to, dim_note(dim)),
        columns: vec!["科目代碼", "科目名稱", "期初餘額", "本期借方", "本期貸方", "期末借餘", "期末貸餘"],
        rows,
    }
}

pub fn general_ledger(accts: &[GeneralLedgerAccount], company: &str, from: &str, to: &str, dim: &Option<String>) -> Table {
    let mut rows = Vec::new();
    for a in accts {
        rows.push(vec![a.code.clone().into(), a.name.clone().into(), "期初".into(), Cell::Empty, Cell::Empty, a.opening.into()]);
        for m in &a.months {
            rows.push(vec![a.code.clone().into(), a.name.clone().into(), m.period.clone().into(), m.debit.into(), m.credit.into(), m.balance.into()]);
        }
        rows.push(vec![a.code.clone().into(), a.name.clone().into(), "合計".into(), a.debit.into(), a.credit.into(), a.closing.into()]);
    }
    Table {
        title: format!("{company} 總分類帳"),
        subtitle: format!("{from} 至 {to}{}", dim_note(dim)),
        columns: vec!["科目代碼", "科目名稱", "期間", "借方", "貸方", "餘額"],
        rows,
    }
}

pub fn subsidiary_ledger(s: &SubsidiaryLedger, company: &str, from: &str, to: &str, dim: &Option<String>) -> Table {
    let mut rows = vec![vec![Cell::Empty, Cell::Empty, "期初餘額".into(), Cell::Empty, Cell::Empty, Cell::Empty, s.opening.into()]];
    for l in &s.lines {
        rows.push(vec![
            l.date.clone().into(),
            l.entry_no.clone().into(),
            l.description.clone().into(),
            l.memo.clone().unwrap_or_default().into(),
            l.debit.into(),
            l.credit.into(),
            l.balance.into(),
        ]);
    }
    rows.push(vec![Cell::Empty, Cell::Empty, "合計".into(), Cell::Empty, s.debit.into(), s.credit.into(), s.closing.into()]);
    Table {
        title: format!("{company} 明細分類帳　{} {}", s.code, s.name),
        subtitle: format!("{from} 至 {to}{}", dim_note(dim)),
        columns: vec!["日期", "傳票號碼", "摘要", "備註", "借方", "貸方", "餘額"],
        rows,
    }
}

fn push_section(rows: &mut Vec<Vec<Cell>>, s: &StatementSection) {
    rows.push(vec!["".into(), s.title.clone().into(), Cell::Empty]);
    for l in &s.lines {
        rows.push(vec![l.code.clone().into(), format!("　{}", l.name).into(), l.amount.into()]);
    }
    rows.push(vec!["".into(), format!("{}合計", s.title).into(), s.total.into()]);
}

pub fn balance_sheet(b: &BalanceSheet, company: &str) -> Table {
    let mut rows = Vec::new();
    push_section(&mut rows, &b.assets);
    push_section(&mut rows, &b.liabilities);
    push_section(&mut rows, &b.equity);
    rows.push(vec!["".into(), "負債及權益合計".into(), b.total_liabilities_and_equity.into()]);
    Table { title: format!("{company} 資產負債表"), subtitle: format!("{}", b.as_of), columns: vec!["科目代碼", "項目", "金額"], rows }
}

pub fn income_statement(i: &IncomeStatement, company: &str, dim: &Option<String>) -> Table {
    let mut rows = Vec::new();
    push_section(&mut rows, &i.revenue);
    push_section(&mut rows, &i.cost);
    rows.push(vec!["".into(), "營業毛利".into(), i.gross_profit.into()]);
    push_section(&mut rows, &i.expenses);
    rows.push(vec!["".into(), "營業利益（損失）".into(), i.operating_income.into()]);
    push_section(&mut rows, &i.non_operating_income);
    push_section(&mut rows, &i.non_operating_expense);
    rows.push(vec!["".into(), "稅前淨利（淨損）".into(), i.income_before_tax.into()]);
    push_section(&mut rows, &i.tax);
    rows.push(vec!["".into(), "本期淨利（淨損）".into(), i.net_income.into()]);
    Table {
        title: format!("{company} 損益表"),
        subtitle: format!("{} 至 {}{}", i.from, i.to, dim_note(dim)),
        columns: vec!["科目代碼", "項目", "金額"],
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_formatting() {
        assert_eq!(money_str(Money(123456)), if MINOR_UNIT_SCALE == 100 { "1234.56" } else { "123456" });
        assert_eq!(money_str(Money(-5)), if MINOR_UNIT_SCALE == 100 { "-0.05" } else { "-5" });
    }

    #[test]
    fn csv_has_bom_and_escapes() {
        let t = Table { title: "a,b".into(), subtitle: String::new(), columns: vec!["x"], rows: vec![vec!["he said \"hi\"".into()]] };
        let s = String::from_utf8(t.to_csv()).unwrap();
        assert!(s.starts_with('\u{feff}'));
        assert!(s.contains("\"a,b\""));
        assert!(s.contains("\"he said \"\"hi\"\"\""));
    }

    #[test]
    fn xlsx_builds() {
        let t = Table { title: "t".into(), subtitle: String::new(), columns: vec!["x", "y"], rows: vec![vec!["a".into(), Money(100).into()]] };
        assert!(t.to_xlsx().unwrap().starts_with(b"PK"));
    }
}

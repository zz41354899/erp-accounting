//! 報表：試算表、總分類帳、明細分類帳、資產負債表、損益表。
//!
//! 只讀已過帳資料。已關帳期間不可變，所以同一份報表任何時候重跑結果都一樣。
//! 金額一律以借方為正計算，再依科目正常餘額方向轉成顯示用的正負號。

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{CoreError, CoreResult, Money};

/// 年度結帳傳票的來源代碼。損益表要排除，否則全年損益會被沖成零。
pub const YEAR_END_SOURCE: &str = "year_end_close";

/// 維度篩選，格式 "dept:SALES"。
#[derive(Debug, Clone, Deserialize)]
pub struct DimFilter {
    pub type_code: String,
    pub value_code: String,
}

impl DimFilter {
    pub fn parse(s: &str) -> CoreResult<Option<Self>> {
        if s.trim().is_empty() {
            return Ok(None);
        }
        let (t, v) = s.split_once(':').ok_or_else(|| CoreError::Invalid("維度篩選格式為 類別:值，例如 dept:SALES".into()))?;
        Ok(Some(DimFilter { type_code: t.into(), value_code: v.into() }))
    }
}

/// 套用維度篩選的 SQL 片段（line 別名為 l）。
fn dim_sql(dim: &Option<DimFilter>) -> &'static str {
    if dim.is_some() {
        " AND EXISTS (SELECT 1 FROM journal_line_dimensions d JOIN dimension_types t ON t.id = d.type_id
                      JOIN dimension_values v ON v.id = d.value_id
                      WHERE d.line_id = l.id AND t.code = ?4 AND v.code = ?5)"
    } else {
        " AND ?4 IS NULL AND ?5 IS NULL"
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct AccountRow {
    id: i64,
    code: String,
    name: String,
    kind: String,
    normal_side: String,
    parent_id: Option<i64>,
}

async fn all_accounts(pool: &SqlitePool) -> CoreResult<Vec<AccountRow>> {
    Ok(sqlx::query_as("SELECT id, code, name, kind, normal_side, parent_id FROM accounts ORDER BY code").fetch_all(pool).await?)
}

/// 每個科目的頂層科目代碼（例如 4101 → 4）。
fn root_codes(accounts: &[AccountRow]) -> HashMap<i64, String> {
    let by_id: HashMap<i64, &AccountRow> = accounts.iter().map(|a| (a.id, a)).collect();
    accounts
        .iter()
        .map(|a| {
            let mut cur = a;
            while let Some(p) = cur.parent_id.and_then(|p| by_id.get(&p)) {
                cur = p;
            }
            (a.id, cur.code.clone())
        })
        .collect()
}

/// 依正常餘額方向轉換：借方科目 = 借 − 貸，貸方科目 = 貸 − 借。
fn signed(normal_side: &str, debit_minus_credit: i64) -> Money {
    Money(if normal_side == "debit" { debit_minus_credit } else { -debit_minus_credit })
}

/// 科目在日期區間內的借貸合計（含區間前的期初）。
#[derive(Debug, Clone, Default)]
struct Sums {
    opening: i64, // 借方為正
    debit: i64,
    credit: i64,
}

/// 依日期區間彙總每個科目。`from` 為 None 時期初為零、全部算進本期。
async fn sums(
    pool: &SqlitePool,
    from: Option<NaiveDate>,
    to: NaiveDate,
    dim: &Option<DimFilter>,
    exclude_source: Option<&str>,
) -> CoreResult<HashMap<i64, Sums>> {
    let sql = format!(
        "SELECT l.account_id,
                COALESCE(SUM(CASE WHEN ?1 IS NOT NULL AND l.entry_date < ?1 THEN l.debit - l.credit END), 0),
                COALESCE(SUM(CASE WHEN ?1 IS NULL OR l.entry_date >= ?1 THEN l.debit END), 0),
                COALESCE(SUM(CASE WHEN ?1 IS NULL OR l.entry_date >= ?1 THEN l.credit END), 0)
         FROM posted_lines l
         WHERE l.entry_date <= ?2 AND (?3 IS NULL OR l.source <> ?3){}
         GROUP BY l.account_id",
        dim_sql(dim)
    );
    let rows: Vec<(i64, i64, i64, i64)> = sqlx::query_as(&sql)
        .bind(from.map(|d| d.to_string()))
        .bind(to.to_string())
        .bind(exclude_source)
        .bind(dim.as_ref().map(|d| d.type_code.clone()))
        .bind(dim.as_ref().map(|d| d.value_code.clone()))
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(id, o, d, c)| (id, Sums { opening: o, debit: d, credit: c })).collect())
}

// ---------------------------------------------------------------- 試算表

#[derive(Debug, Clone, Serialize)]
pub struct TrialBalanceLine {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub normal_side: String,
    /// 期初餘額（依正常方向）
    pub opening: Money,
    pub debit: Money,
    pub credit: Money,
    /// 期末餘額（依正常方向）
    pub closing: Money,
    /// 期末餘額放在借方或貸方欄（餘額式試算表）
    pub closing_debit: Money,
    pub closing_credit: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrialBalance {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub lines: Vec<TrialBalanceLine>,
    pub total_debit: Money,
    pub total_credit: Money,
    pub total_closing_debit: Money,
    pub total_closing_credit: Money,
}

pub async fn trial_balance(pool: &SqlitePool, from: NaiveDate, to: NaiveDate, dim: &Option<DimFilter>) -> CoreResult<TrialBalance> {
    let accounts = all_accounts(pool).await?;
    let s = sums(pool, Some(from), to, dim, None).await?;
    let mut lines = Vec::new();
    for a in &accounts {
        let Some(x) = s.get(&a.id) else { continue };
        let close = x.opening + x.debit - x.credit;
        if x.opening == 0 && x.debit == 0 && x.credit == 0 {
            continue;
        }
        lines.push(TrialBalanceLine {
            code: a.code.clone(),
            name: a.name.clone(),
            kind: a.kind.clone(),
            normal_side: a.normal_side.clone(),
            opening: signed(&a.normal_side, x.opening),
            debit: Money(x.debit),
            credit: Money(x.credit),
            closing: signed(&a.normal_side, close),
            closing_debit: Money(close.max(0)),
            closing_credit: Money((-close).max(0)),
        });
    }
    let sum = |f: fn(&TrialBalanceLine) -> Money| lines.iter().map(f).sum::<Money>();
    Ok(TrialBalance {
        from,
        to,
        total_debit: sum(|l| l.debit),
        total_credit: sum(|l| l.credit),
        total_closing_debit: sum(|l| l.closing_debit),
        total_closing_credit: sum(|l| l.closing_credit),
        lines,
    })
}

// ---------------------------------------------------------------- 總分類帳

#[derive(Debug, Clone, Serialize)]
pub struct GeneralLedgerMonth {
    pub period: String,
    pub debit: Money,
    pub credit: Money,
    pub balance: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeneralLedgerAccount {
    pub code: String,
    pub name: String,
    pub normal_side: String,
    pub opening: Money,
    pub months: Vec<GeneralLedgerMonth>,
    pub debit: Money,
    pub credit: Money,
    pub closing: Money,
}

/// 總分類帳：每個科目按月彙總借貸與餘額。
pub async fn general_ledger(
    pool: &SqlitePool,
    from: NaiveDate,
    to: NaiveDate,
    account_code: Option<&str>,
    dim: &Option<DimFilter>,
) -> CoreResult<Vec<GeneralLedgerAccount>> {
    let accounts = all_accounts(pool).await?;
    let opening = sums(pool, Some(from), to, dim, None).await?;
    let sql = format!(
        "SELECT l.account_id, l.period, SUM(l.debit), SUM(l.credit) FROM posted_lines l
         WHERE l.entry_date >= ?1 AND l.entry_date <= ?2 AND ?3 IS NULL{}
         GROUP BY l.account_id, l.period ORDER BY l.period",
        dim_sql(dim)
    );
    let rows: Vec<(i64, String, i64, i64)> = sqlx::query_as(&sql)
        .bind(from.to_string())
        .bind(to.to_string())
        .bind(None::<String>)
        .bind(dim.as_ref().map(|d| d.type_code.clone()))
        .bind(dim.as_ref().map(|d| d.value_code.clone()))
        .fetch_all(pool)
        .await?;
    let mut out = Vec::new();
    for a in accounts.iter().filter(|a| account_code.is_none_or(|c| c == a.code)) {
        let Some(s) = opening.get(&a.id) else { continue };
        let mut bal = s.opening;
        let months = rows
            .iter()
            .filter(|r| r.0 == a.id)
            .map(|(_, p, d, c)| {
                bal += d - c;
                GeneralLedgerMonth { period: p.clone(), debit: Money(*d), credit: Money(*c), balance: signed(&a.normal_side, bal) }
            })
            .collect();
        out.push(GeneralLedgerAccount {
            code: a.code.clone(),
            name: a.name.clone(),
            normal_side: a.normal_side.clone(),
            opening: signed(&a.normal_side, s.opening),
            months,
            debit: Money(s.debit),
            credit: Money(s.credit),
            closing: signed(&a.normal_side, s.opening + s.debit - s.credit),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------- 明細分類帳

#[derive(Debug, Clone, Serialize)]
pub struct LedgerLine {
    pub entry_id: i64,
    pub entry_no: String,
    pub date: String,
    pub description: String,
    pub memo: Option<String>,
    pub debit: Money,
    pub credit: Money,
    pub balance: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubsidiaryLedger {
    pub code: String,
    pub name: String,
    pub normal_side: String,
    pub opening: Money,
    pub lines: Vec<LedgerLine>,
    pub debit: Money,
    pub credit: Money,
    pub closing: Money,
}

/// 明細分類帳：單一科目逐筆分錄與累計餘額。
pub async fn subsidiary_ledger(
    pool: &SqlitePool,
    account_code: &str,
    from: NaiveDate,
    to: NaiveDate,
    dim: &Option<DimFilter>,
) -> CoreResult<SubsidiaryLedger> {
    let accounts = all_accounts(pool).await?;
    let a = accounts.iter().find(|a| a.code == account_code).ok_or_else(|| CoreError::AccountNotFound(account_code.into()))?;
    let s = sums(pool, Some(from), to, dim, None).await?.remove(&a.id).unwrap_or_default();
    let sql = format!(
        "SELECT l.entry_id, l.entry_no, l.entry_date, l.description, l.memo, l.debit, l.credit FROM posted_lines l
         WHERE l.account_id = ?1 AND l.entry_date >= ?2 AND l.entry_date <= ?3{}
         ORDER BY l.entry_date, l.entry_no, l.line_no",
        dim_sql(dim)
    );
    let rows: Vec<(i64, String, String, String, Option<String>, i64, i64)> = sqlx::query_as(&sql)
        .bind(a.id)
        .bind(from.to_string())
        .bind(to.to_string())
        .bind(dim.as_ref().map(|d| d.type_code.clone()))
        .bind(dim.as_ref().map(|d| d.value_code.clone()))
        .fetch_all(pool)
        .await?;
    let mut bal = s.opening;
    let lines = rows
        .into_iter()
        .map(|(entry_id, entry_no, date, description, memo, d, c)| {
            bal += d - c;
            LedgerLine { entry_id, entry_no, date, description, memo, debit: Money(d), credit: Money(c), balance: signed(&a.normal_side, bal) }
        })
        .collect();
    Ok(SubsidiaryLedger {
        code: a.code.clone(),
        name: a.name.clone(),
        normal_side: a.normal_side.clone(),
        opening: signed(&a.normal_side, s.opening),
        lines,
        debit: Money(s.debit),
        credit: Money(s.credit),
        closing: signed(&a.normal_side, s.opening + s.debit - s.credit),
    })
}

// ---------------------------------------------------------------- 財務報表

#[derive(Debug, Clone, Serialize)]
pub struct StatementLine {
    pub code: String,
    pub name: String,
    pub amount: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatementSection {
    pub key: String,
    pub title: String,
    pub lines: Vec<StatementLine>,
    pub total: Money,
}

#[derive(Debug, Clone, Serialize)]
pub struct BalanceSheet {
    pub as_of: NaiveDate,
    pub assets: StatementSection,
    pub liabilities: StatementSection,
    pub equity: StatementSection,
    /// 尚未結轉的本期損益（已包含在權益合計內）
    pub current_profit: Money,
    pub total_liabilities_and_equity: Money,
    pub balanced: bool,
}

fn section(key: &str, title: &str, lines: Vec<StatementLine>) -> StatementSection {
    let total = lines.iter().map(|l| l.amount).sum();
    StatementSection { key: key.into(), title: title.into(), lines, total }
}

/// 資產負債表（截至指定日）。資產以借方為正，負債與權益以貸方為正；
/// 備抵科目（例如累計折舊）在資產段顯示為負數。
pub async fn balance_sheet(pool: &SqlitePool, as_of: NaiveDate) -> CoreResult<BalanceSheet> {
    let accounts = all_accounts(pool).await?;
    let s = sums(pool, None, as_of, &None, None).await?;
    let bal = |a: &AccountRow| s.get(&a.id).map(|x| x.debit - x.credit).unwrap_or(0);
    let mut assets = Vec::new();
    let mut liabilities = Vec::new();
    let mut equity = Vec::new();
    let mut pl = 0i64; // 損益科目借方為正
    for a in &accounts {
        let b = bal(a);
        if b == 0 {
            continue;
        }
        let line = |amount: i64| StatementLine { code: a.code.clone(), name: a.name.clone(), amount: Money(amount) };
        match a.kind.as_str() {
            "asset" => assets.push(line(b)),
            "liability" => liabilities.push(line(-b)),
            "equity" => equity.push(line(-b)),
            _ => pl += b,
        }
    }
    let current_profit = Money(-pl);
    if current_profit.0 != 0 {
        equity.push(StatementLine { code: String::new(), name: "本期損益（未結轉）".into(), amount: current_profit });
    }
    let assets = section("assets", "資產", assets);
    let liabilities = section("liabilities", "負債", liabilities);
    let equity = section("equity", "權益", equity);
    let total = liabilities.total + equity.total;
    Ok(BalanceSheet { as_of, balanced: total == assets.total, total_liabilities_and_equity: total, assets, liabilities, equity, current_profit })
}

#[derive(Debug, Clone, Serialize)]
pub struct IncomeStatement {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub revenue: StatementSection,
    pub cost: StatementSection,
    pub gross_profit: Money,
    pub expenses: StatementSection,
    pub operating_income: Money,
    pub non_operating_income: StatementSection,
    pub non_operating_expense: StatementSection,
    pub income_before_tax: Money,
    pub tax: StatementSection,
    pub net_income: Money,
}

/// 損益表（日期區間）。依頂層科目分段：4 營業收入、5 營業成本、6 營業費用、
/// 7 營業外（依科目類別分收入與支出）、8 所得稅。收入段以貸方為正，其他以借方為正。
pub async fn income_statement(pool: &SqlitePool, from: NaiveDate, to: NaiveDate, dim: &Option<DimFilter>) -> CoreResult<IncomeStatement> {
    let accounts = all_accounts(pool).await?;
    let roots = root_codes(&accounts);
    let s = sums(pool, Some(from), to, dim, Some(YEAR_END_SOURCE)).await?;
    let (mut rev, mut cost, mut exp, mut noi, mut noe, mut tax) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    for a in accounts.iter().filter(|a| a.kind == "revenue" || a.kind == "expense") {
        let Some(x) = s.get(&a.id) else { continue };
        let dmc = x.debit - x.credit;
        if dmc == 0 {
            continue;
        }
        let line = |amount: i64| StatementLine { code: a.code.clone(), name: a.name.clone(), amount: Money(amount) };
        match (roots[&a.id].as_str(), a.kind.as_str()) {
            ("4", _) => rev.push(line(-dmc)),
            ("5", _) => cost.push(line(dmc)),
            ("6", _) => exp.push(line(dmc)),
            ("8", _) => tax.push(line(dmc)),
            (_, "revenue") => noi.push(line(-dmc)),
            _ => noe.push(line(dmc)),
        }
    }
    let revenue = section("revenue", "營業收入", rev);
    let cost = section("cost", "營業成本", cost);
    let expenses = section("expenses", "營業費用", exp);
    let non_operating_income = section("non_operating_income", "營業外收入", noi);
    let non_operating_expense = section("non_operating_expense", "營業外支出", noe);
    let tax = section("tax", "所得稅費用", tax);
    let gross_profit = Money(revenue.total.0 - cost.total.0);
    let operating_income = Money(gross_profit.0 - expenses.total.0);
    let income_before_tax = Money(operating_income.0 + non_operating_income.total.0 - non_operating_expense.total.0);
    let net_income = Money(income_before_tax.0 - tax.total.0);
    Ok(IncomeStatement {
        from,
        to,
        revenue,
        cost,
        gross_profit,
        expenses,
        operating_income,
        non_operating_income,
        non_operating_expense,
        income_before_tax,
        tax,
        net_income,
    })
}

/// 期間字串 YYYY-MM 轉成該月第一天與最後一天。
pub fn period_bounds(period: &str) -> CoreResult<(NaiveDate, NaiveDate)> {
    let first = NaiveDate::parse_from_str(&format!("{period}-01"), "%Y-%m-%d").map_err(|_| CoreError::Invalid(format!("期間格式錯誤：{period}")))?;
    let next = if first.format("%m").to_string() == "12" {
        NaiveDate::from_ymd_opt(first.format("%Y").to_string().parse::<i32>().unwrap() + 1, 1, 1).unwrap()
    } else {
        first.checked_add_months(chrono::Months::new(1)).unwrap()
    };
    Ok((first, next.pred_opt().unwrap()))
}

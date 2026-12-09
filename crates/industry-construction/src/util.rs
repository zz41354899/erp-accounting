//! 共用：單號、分錄、四捨五入、成本類別。

use chrono::NaiveDate;
use erp_core::service::Tx;
use erp_core::Money;
use erp_module_api::{JournalLineDraft as L, ModuleError, ModuleResult};

pub const PROJECT_DIMENSION: &str = "project";

pub const CATEGORIES: [(&str, &str, &str); 5] = [
    ("material", "材料", "con_material"),
    ("subcontract", "外包", "con_subcontract"),
    ("labor", "人工", "con_labor"),
    ("equipment", "機具設備", "con_equipment"),
    ("other", "其他工程費用", "con_other"),
];

pub fn category_role(cat: &str) -> ModuleResult<&'static str> {
    CATEGORIES.iter().find(|c| c.0 == cat).map(|c| c.2).ok_or_else(|| ModuleError::invalid(format!("成本類別 {cat} 不存在")))
}

pub fn div_round(a: i128, b: i128) -> i64 {
    if b == 0 {
        return 0;
    }
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    (if a >= 0 { (a + b / 2) / b } else { -((-a + b / 2) / b) }) as i64
}

pub fn vat_round(net: i64) -> i64 {
    let scale = erp_core::money::MINOR_UNIT_SCALE;
    div_round(net as i128 * 5, 100 * scale as i128) * scale
}

pub async fn next_no(tx: &mut Tx<'_>, table: &str, no_col: &str, date_col: &str, prefix: &str, date: NaiveDate) -> ModuleResult<String> {
    let seq: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) + 1 FROM {table} WHERE substr({date_col}, 1, 7) = ? AND {no_col} LIKE ?"))
        .bind(date.format("%Y-%m").to_string())
        .bind(format!("{prefix}-{}-%", date.format("%Y%m")))
        .fetch_one(&mut **tx)
        .await?;
    Ok(format!("{prefix}-{}-{seq:04}", date.format("%Y%m")))
}

pub fn push(lines: &mut Vec<L>, code: &str, amount: i64, memo: &str) {
    if amount > 0 {
        lines.push(L::debit(code, Money(amount)).memo(memo.to_string()));
    } else if amount < 0 {
        lines.push(L::credit(code, Money(-amount)).memo(memo.to_string()));
    }
}

pub fn push_dim(lines: &mut Vec<L>, code: &str, amount: i64, memo: &str, project: &str) {
    let before = lines.len();
    push(lines, code, amount, memo);
    if lines.len() > before {
        let l = lines.pop().unwrap();
        lines.push(l.dim(PROJECT_DIMENSION, project));
    }
}

pub struct Project {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub customer_code: String,
    pub contract_amount: i64,
    pub retention_bp: i64,
    pub status: String,
    pub start_date: String,
}

pub async fn project(tx: &mut Tx<'_>, code: &str) -> ModuleResult<Project> {
    let r: Option<(i64, String, String, String, i64, i64, String, String)> = sqlx::query_as(
        "SELECT p.id, p.code, p.name, c.code, p.contract_amount, p.retention_bp, p.status, p.start_date
         FROM con_projects p JOIN counterparties c ON c.id = p.customer_id WHERE p.code = ?",
    )
    .bind(code.trim())
    .fetch_optional(&mut **tx)
    .await?;
    let (id, code, name, customer_code, contract_amount, retention_bp, status, start_date) =
        r.ok_or_else(|| ModuleError::not_found(format!("找不到工程 {code}")))?;
    Ok(Project { id, code, name, customer_code, contract_amount, retention_bp, status, start_date })
}

pub async fn counterparty_id(tx: &mut Tx<'_>, code: &str) -> ModuleResult<i64> {
    sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ?")
        .bind(code.trim())
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到往來對象 {code}")))
}

pub fn clean_invoice(s: &Option<String>) -> Option<String> {
    s.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty())
}

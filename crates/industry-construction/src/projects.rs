//! 工程合約：建立、預算（預估總成本）、追加減帳與預算修正、完工。

use std::collections::BTreeMap;

use chrono::NaiveDate;
use erp_core::dimensions;
use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::util::{project, CATEGORIES, PROJECT_DIMENSION};

#[derive(Debug, Clone, Deserialize)]
pub struct NewProject {
    pub code: String,
    pub name: String,
    pub customer_code: String,
    /// 合約總價（未稅）
    pub contract_amount: i64,
    /// 業主保留款比例，萬分比（5% = 500）
    #[serde(default)]
    pub retention_bp: i64,
    pub start_date: NaiveDate,
    pub end_date: Option<NaiveDate>,
    #[serde(default)]
    pub site: String,
    /// 各類別預算
    #[serde(default)]
    pub budgets: BTreeMap<String, i64>,
}

fn check_budgets(b: &BTreeMap<String, i64>) -> ModuleResult<i64> {
    let mut total = 0;
    for (k, v) in b {
        if !CATEGORIES.iter().any(|c| c.0 == k) {
            return Err(ModuleError::invalid(format!("成本類別 {k} 不存在")));
        }
        if *v < 0 {
            return Err(ModuleError::invalid("預算不能為負"));
        }
        total += v;
    }
    Ok(total)
}

pub async fn create(ctx: &ModuleContext, p: &NewProject) -> ModuleResult<i64> {
    if p.code.trim().is_empty() || p.name.trim().is_empty() {
        return Err(ModuleError::invalid("工程代碼與名稱必填"));
    }
    if p.contract_amount <= 0 {
        return Err(ModuleError::invalid("合約金額必須大於零"));
    }
    if !(0..=3000).contains(&p.retention_bp) {
        return Err(ModuleError::invalid("保留款比例應在 0% 到 30% 之間"));
    }
    let est = check_budgets(&p.budgets)?;
    let mut tx = ctx.pool.begin().await?;
    let cid: i64 = sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ? AND kind IN ('customer','both')")
        .bind(p.customer_code.trim())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到業主（客戶）{}", p.customer_code)))?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO con_projects (code, name, customer_id, contract_amount, retention_bp, start_date, end_date, site) VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(p.code.trim())
    .bind(p.name.trim())
    .bind(cid)
    .bind(p.contract_amount)
    .bind(p.retention_bp)
    .bind(p.start_date.to_string())
    .bind(p.end_date.map(|d| d.to_string()))
    .bind(p.site.trim())
    .fetch_one(&mut *tx)
    .await?;
    for (k, v) in &p.budgets {
        sqlx::query("INSERT INTO con_budgets (project_id, category, amount) VALUES (?, ?, ?)").bind(id).bind(k).bind(v).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO con_revisions (project_id, contract_amount, est_cost, memo) VALUES (?, ?, ?, '簽約')")
        .bind(id)
        .bind(p.contract_amount)
        .bind(est)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // 分析維度「專案」：工程成本分錄會標上，可在核心報表依工程篩選
    if !dimensions::types(&ctx.pool).await?.iter().any(|t| t.code == PROJECT_DIMENSION) {
        dimensions::create_type(&ctx.pool, PROJECT_DIMENSION, "專案").await?;
    }
    if !dimensions::values(&ctx.pool, Some(PROJECT_DIMENSION)).await?.iter().any(|v| v.code == p.code.trim()) {
        dimensions::create_value(&ctx.pool, PROJECT_DIMENSION, p.code.trim(), p.name.trim()).await?;
    }
    Ok(id)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Revision {
    pub code: String,
    /// 追加減帳後的合約總價（未稅）；不變可省略
    pub contract_amount: Option<i64>,
    /// 修正後的各類別預算；省略的類別不變
    #[serde(default)]
    pub budgets: BTreeMap<String, i64>,
    #[serde(default)]
    pub memo: String,
}

/// 追加減帳或修正預估成本。已認列的收入不追溯，下次認列時依新的比例調整（會計估計變動）。
pub async fn revise(ctx: &ModuleContext, r: &Revision) -> ModuleResult<()> {
    check_budgets(&r.budgets)?;
    if r.contract_amount.is_some_and(|a| a <= 0) {
        return Err(ModuleError::invalid("合約金額必須大於零"));
    }
    let mut tx = ctx.pool.begin().await?;
    let p = project(&mut tx, &r.code).await?;
    if p.status == "completed" {
        return Err(ModuleError::invalid("工程已完工，不能再修改合約或預算"));
    }
    if let Some(a) = r.contract_amount {
        let billed: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_billings WHERE project_id = ?").bind(p.id).fetch_one(&mut *tx).await?;
        if a < billed {
            return Err(ModuleError::invalid("合約金額不能低於已估驗金額"));
        }
        sqlx::query("UPDATE con_projects SET contract_amount = ? WHERE id = ?").bind(a).bind(p.id).execute(&mut *tx).await?;
    }
    for (k, v) in &r.budgets {
        sqlx::query("INSERT INTO con_budgets (project_id, category, amount) VALUES (?, ?, ?) ON CONFLICT (project_id, category) DO UPDATE SET amount = excluded.amount")
            .bind(p.id)
            .bind(k)
            .bind(v)
            .execute(&mut *tx)
            .await?;
    }
    let est: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_budgets WHERE project_id = ?").bind(p.id).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO con_revisions (project_id, contract_amount, est_cost, memo) VALUES (?, ?, ?, ?)")
        .bind(p.id)
        .bind(r.contract_amount.unwrap_or(p.contract_amount))
        .bind(est)
        .bind(r.memo.trim())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ProjectRow {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub customer_code: String,
    pub customer_name: String,
    pub contract_amount: i64,
    pub retention_bp: i64,
    pub start_date: String,
    pub end_date: Option<String>,
    pub site: String,
    pub status: String,
    pub completed_date: Option<String>,
    pub est_cost: i64,
    pub cum_cost: i64,
    pub billed: i64,
    pub retention_held: i64,
    pub recognized: i64,
    pub pct_bp: i64,
}

const PROJECT_SELECT: &str = "SELECT p.id, p.code, p.name, c.code AS customer_code, c.name AS customer_name, p.contract_amount, p.retention_bp,
        p.start_date, p.end_date, p.site, p.status, p.completed_date,
        COALESCE((SELECT SUM(amount) FROM con_budgets WHERE project_id = p.id), 0) AS est_cost,
        COALESCE((SELECT SUM(net) FROM con_costs WHERE project_id = p.id), 0) AS cum_cost,
        COALESCE((SELECT SUM(amount) FROM con_billings WHERE project_id = p.id), 0) AS billed,
        COALESCE((SELECT SUM(retention) FROM con_billings WHERE project_id = p.id), 0)
          - COALESCE((SELECT SUM(amount) FROM con_retention_releases WHERE project_id = p.id AND kind = 'receivable'), 0) AS retention_held,
        COALESCE((SELECT cum_revenue FROM con_recognitions WHERE project_id = p.id ORDER BY id DESC LIMIT 1), 0) AS recognized,
        COALESCE((SELECT pct_bp FROM con_recognitions WHERE project_id = p.id ORDER BY id DESC LIMIT 1), 0) AS pct_bp
    FROM con_projects p JOIN counterparties c ON c.id = p.customer_id";

pub async fn list(ctx: &ModuleContext) -> ModuleResult<Vec<ProjectRow>> {
    Ok(sqlx::query_as(&format!("{PROJECT_SELECT} ORDER BY p.status, p.start_date DESC, p.code")).fetch_all(&ctx.pool).await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryLine {
    pub category: &'static str,
    pub label: &'static str,
    pub budget: i64,
    pub actual: i64,
}

pub async fn detail(ctx: &ModuleContext, code: &str) -> ModuleResult<serde_json::Value> {
    let p: ProjectRow = sqlx::query_as(&format!("{PROJECT_SELECT} WHERE p.code = ?"))
        .bind(code)
        .fetch_optional(&ctx.pool)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到工程 {code}")))?;
    let mut cats = Vec::new();
    for (cat, label, _) in CATEGORIES {
        let budget: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_budgets WHERE project_id = ? AND category = ?")
            .bind(p.id)
            .bind(cat)
            .fetch_one(&ctx.pool)
            .await?;
        let actual: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(net), 0) FROM con_costs WHERE project_id = ? AND category = ?")
            .bind(p.id)
            .bind(cat)
            .fetch_one(&ctx.pool)
            .await?;
        cats.push(CategoryLine { category: cat, label, budget, actual });
    }
    let revisions: Vec<(String, i64, i64, String)> =
        sqlx::query_as("SELECT revised_at, contract_amount, est_cost, memo FROM con_revisions WHERE project_id = ? ORDER BY id").bind(p.id).fetch_all(&ctx.pool).await?;
    let recognitions: Vec<(String, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT as_of, pct_bp, cum_cost, est_cost, cum_revenue, provision FROM con_recognitions WHERE project_id = ? ORDER BY id",
    )
    .bind(p.id)
    .fetch_all(&ctx.pool)
    .await?;
    Ok(serde_json::json!({
        "project": p,
        "categories": cats,
        "revisions": revisions.into_iter().map(|r| serde_json::json!({"revised_at": r.0, "contract_amount": r.1, "est_cost": r.2, "memo": r.3})).collect::<Vec<_>>(),
        "recognitions": recognitions.into_iter().map(|r| serde_json::json!({"as_of": r.0, "pct_bp": r.1, "cum_cost": r.2, "est_cost": r.3, "cum_revenue": r.4, "provision": r.5})).collect::<Vec<_>>(),
    }))
}

use chrono::{Days, NaiveDate};
use erp_core::arap::{self, DocKind, NewDocument};
use erp_core::chart::role_code;
use erp_core::money::MINOR_UNIT_SCALE;
use erp_core::service::post_in_tx;
use erp_core::{dimensions, Money};
use erp_module_api::{JournalDraft, JournalLineDraft as L, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

pub const PROJECT_DIMENSION: &str = "project";

/// 營業稅 5%，以元四捨五入
fn vat(net: i64) -> i64 {
    (net * 5 + 50 * MINOR_UNIT_SCALE) / (100 * MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE
}

// ---------------------------------------------------------------- 服務項目

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Service {
    #[serde(default)]
    pub id: i64,
    pub code: String,
    pub name: String,
    #[serde(default = "hour")]
    pub unit: String,
    /// 單價（系統金額單位）
    pub rate: i64,
}

fn hour() -> String {
    "小時".into()
}

pub async fn services(ctx: &ModuleContext) -> ModuleResult<Vec<Service>> {
    Ok(sqlx::query_as("SELECT id, code, name, unit, rate FROM svc_services ORDER BY code").fetch_all(&ctx.pool).await?)
}

pub async fn create_service(ctx: &ModuleContext, s: &Service) -> ModuleResult<i64> {
    if s.code.trim().is_empty() || s.name.trim().is_empty() {
        return Err(ModuleError::invalid("服務代碼與名稱必填"));
    }
    Ok(sqlx::query_scalar("INSERT INTO svc_services (code, name, unit, rate) VALUES (?, ?, ?, ?) RETURNING id")
        .bind(s.code.trim())
        .bind(s.name.trim())
        .bind(&s.unit)
        .bind(s.rate)
        .fetch_one(&ctx.pool)
        .await?)
}

// ---------------------------------------------------------------- 專案

#[derive(Debug, Clone, Deserialize)]
pub struct NewProject {
    pub code: String,
    pub name: String,
    pub customer_code: String,
    #[serde(default)]
    pub budget: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Project {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub customer_code: String,
    pub customer_name: String,
    pub budget: i64,
}

pub async fn projects(ctx: &ModuleContext) -> ModuleResult<Vec<Project>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.code, p.name, c.code AS customer_code, c.name AS customer_name, p.budget
         FROM svc_projects p JOIN counterparties c ON c.id = p.counterparty_id ORDER BY p.code",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 建立專案，並在核心的「專案」分析維度下建立同代碼的維度值。
pub async fn create_project(ctx: &ModuleContext, p: &NewProject) -> ModuleResult<i64> {
    if p.code.trim().is_empty() || p.name.trim().is_empty() {
        return Err(ModuleError::invalid("專案代碼與名稱必填"));
    }
    let cid: i64 = sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ? AND kind IN ('customer','both')")
        .bind(&p.customer_code)
        .fetch_optional(&ctx.pool)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到客戶 {}", p.customer_code)))?;
    if !dimensions::types(&ctx.pool).await?.iter().any(|t| t.code == PROJECT_DIMENSION) {
        dimensions::create_type(&ctx.pool, PROJECT_DIMENSION, "專案").await?;
    }
    let id = sqlx::query_scalar("INSERT INTO svc_projects (code, name, counterparty_id, budget) VALUES (?, ?, ?, ?) RETURNING id")
        .bind(p.code.trim())
        .bind(p.name.trim())
        .bind(cid)
        .bind(p.budget)
        .fetch_one(&ctx.pool)
        .await?;
    if !dimensions::values(&ctx.pool, Some(PROJECT_DIMENSION)).await?.iter().any(|v| v.code == p.code.trim()) {
        dimensions::create_value(&ctx.pool, PROJECT_DIMENSION, p.code.trim(), p.name.trim()).await?;
    }
    Ok(id)
}

async fn project_id(ctx: &ModuleContext, code: &str) -> ModuleResult<(i64, String, String)> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.name, c.code FROM svc_projects p JOIN counterparties c ON c.id = p.counterparty_id WHERE p.code = ?",
    )
    .bind(code)
    .fetch_optional(&ctx.pool)
    .await?
    .ok_or_else(|| ModuleError::not_found(format!("找不到專案 {code}")))?)
}

// ---------------------------------------------------------------- 工時

#[derive(Debug, Clone, Deserialize)]
pub struct NewTime {
    pub date: NaiveDate,
    pub project: String,
    pub service: String,
    #[serde(default)]
    pub staff: String,
    /// 數量，百分之一單位（1.5 小時 = 150）
    pub quantity: i64,
    /// 單價，未填時用服務項目單價
    pub rate: Option<i64>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TimeEntry {
    pub id: i64,
    pub work_date: String,
    pub project: String,
    pub service: String,
    pub staff: String,
    pub quantity: i64,
    pub rate: i64,
    pub amount: i64,
    pub description: String,
    pub bill_no: Option<String>,
}

pub async fn create_time(ctx: &ModuleContext, t: &NewTime) -> ModuleResult<i64> {
    if t.quantity <= 0 {
        return Err(ModuleError::invalid("數量必須大於零"));
    }
    let (pid, _, _) = project_id(ctx, &t.project).await?;
    let (sid, rate): (i64, i64) = sqlx::query_as("SELECT id, rate FROM svc_services WHERE code = ?")
        .bind(&t.service)
        .fetch_optional(&ctx.pool)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到服務項目 {}", t.service)))?;
    let rate = t.rate.unwrap_or(rate);
    let amount = (t.quantity * rate + 50) / 100;
    Ok(sqlx::query_scalar(
        "INSERT INTO svc_time_entries (work_date, project_id, service_id, staff, quantity, rate, amount, description)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(t.date.to_string())
    .bind(pid)
    .bind(sid)
    .bind(&t.staff)
    .bind(t.quantity)
    .bind(rate)
    .bind(amount)
    .bind(&t.description)
    .fetch_one(&ctx.pool)
    .await?)
}

pub async fn delete_time(ctx: &ModuleContext, id: i64) -> ModuleResult<()> {
    let res = sqlx::query("DELETE FROM svc_time_entries WHERE id = ? AND invoice_id IS NULL").bind(id).execute(&ctx.pool).await?;
    if res.rows_affected() == 0 {
        return Err(ModuleError::invalid("找不到未請款的工時紀錄"));
    }
    Ok(())
}

pub async fn time_entries(ctx: &ModuleContext, project: Option<&str>, unbilled_only: bool) -> ModuleResult<Vec<TimeEntry>> {
    Ok(sqlx::query_as(
        "SELECT t.id, t.work_date, p.code AS project, s.code AS service, t.staff, t.quantity, t.rate, t.amount, t.description, i.bill_no
         FROM svc_time_entries t JOIN svc_projects p ON p.id = t.project_id JOIN svc_services s ON s.id = t.service_id
         LEFT JOIN svc_invoices i ON i.id = t.invoice_id
         WHERE (?1 IS NULL OR p.code = ?1) AND (?2 = 0 OR t.invoice_id IS NULL)
         ORDER BY t.work_date DESC, t.id DESC",
    )
    .bind(project)
    .bind(unbilled_only)
    .fetch_all(&ctx.pool)
    .await?)
}

// ---------------------------------------------------------------- 請款

#[derive(Debug, Clone, Deserialize)]
pub struct BillInput {
    pub project: String,
    pub date: NaiveDate,
    pub invoice_no: Option<String>,
    pub invoice_format: Option<String>,
    pub credit_days: Option<u64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Invoice {
    pub id: i64,
    pub bill_no: String,
    pub project: String,
    pub bill_date: String,
    pub invoice_format: String,
    pub invoice_no: Option<String>,
    pub net: i64,
    pub tax: i64,
    pub total: i64,
    pub arap_doc_no: String,
}

pub async fn invoices(ctx: &ModuleContext) -> ModuleResult<Vec<Invoice>> {
    Ok(sqlx::query_as(
        "SELECT i.id, i.bill_no, p.code AS project, i.bill_date, i.invoice_format, i.invoice_no, i.net, i.tax, i.total, i.arap_doc_no
         FROM svc_invoices i JOIN svc_projects p ON p.id = i.project_id ORDER BY i.bill_date DESC, i.id DESC",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 把專案截至請款日的未請款工時開成一張請款單：開立應收帳款並過帳，工時標記為已請款。
pub async fn bill(ctx: &ModuleContext, b: &BillInput) -> ModuleResult<String> {
    let (pid, pname, customer) = project_id(ctx, &b.project).await?;
    let format = b.invoice_format.clone().unwrap_or_else(|| "31".into());
    if !matches!(format.as_str(), "31" | "32" | "35") {
        return Err(ModuleError::invalid("發票格式代號應為 31、32 或 35"));
    }
    let mut tx = ctx.pool.begin().await?;
    let entries: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, amount FROM svc_time_entries WHERE project_id = ? AND invoice_id IS NULL AND work_date <= ?")
            .bind(pid)
            .bind(b.date.to_string())
            .fetch_all(&mut *tx)
            .await?;
    let net: i64 = entries.iter().map(|e| e.1).sum();
    if net <= 0 {
        return Err(ModuleError::invalid("這個專案沒有可請款的工時"));
    }
    let tax = vat(net);
    let revenue = role_code(&mut *tx, "service_revenue").await?;
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM svc_invoices WHERE substr(bill_date, 1, 7) = ?")
        .bind(b.date.format("%Y-%m").to_string())
        .fetch_one(&mut *tx)
        .await?;
    let bill_no = format!("B-{}-{seq:04}", b.date.format("%Y%m"));
    let invoice_no = b.invoice_no.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty());
    let arap_no = arap::create_document_in_tx(
        &mut tx,
        &NewDocument {
            kind: DocKind::Receivable,
            counterparty_code: customer,
            doc_date: b.date,
            due_date: b.date.checked_add_days(Days::new(b.credit_days.unwrap_or(30))).unwrap(),
            description: format!("{pname} 服務費 {bill_no}"),
            invoice_no: invoice_no.clone(),
            net: Money(net),
            tax: Money(tax),
            offset_account_code: revenue,
            source: "services:invoice".into(),
        },
    )
    .await?;
    let entry_id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&arap_no).fetch_one(&mut *tx).await?;
    let inv_id: i64 = sqlx::query_scalar(
        "INSERT INTO svc_invoices (bill_no, project_id, bill_date, invoice_format, invoice_no, net, tax, total, arap_doc_no, entry_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&bill_no)
    .bind(pid)
    .bind(b.date.to_string())
    .bind(&format)
    .bind(&invoice_no)
    .bind(net)
    .bind(tax)
    .bind(net + tax)
    .bind(&arap_no)
    .bind(entry_id)
    .fetch_one(&mut *tx)
    .await?;
    for (id, _) in &entries {
        sqlx::query("UPDATE svc_time_entries SET invoice_id = ? WHERE id = ?").bind(inv_id).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(bill_no)
}

// ---------------------------------------------------------------- 專案成本

#[derive(Debug, Clone, Deserialize)]
pub struct NewCost {
    pub project: String,
    pub date: NaiveDate,
    /// subcontract 外包、material 材料、other 其他
    pub kind: String,
    pub description: String,
    pub counterparty_code: Option<String>,
    /// cash 或 credit
    pub payment: String,
    pub net: i64,
    pub tax: Option<i64>,
    pub invoice_no: Option<String>,
    pub cash_account_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Cost {
    pub id: i64,
    pub cost_date: String,
    pub project: String,
    pub kind: String,
    pub description: String,
    pub counterparty_name: Option<String>,
    pub payment: String,
    pub net: i64,
    pub tax: i64,
    pub invoice_no: Option<String>,
    pub arap_doc_no: Option<String>,
}

pub async fn costs(ctx: &ModuleContext) -> ModuleResult<Vec<Cost>> {
    Ok(sqlx::query_as(
        "SELECT k.id, k.cost_date, p.code AS project, k.kind, k.description, c.name AS counterparty_name, k.payment, k.net, k.tax, k.invoice_no, k.arap_doc_no
         FROM svc_costs k JOIN svc_projects p ON p.id = k.project_id LEFT JOIN counterparties c ON c.id = k.counterparty_id
         ORDER BY k.cost_date DESC, k.id DESC",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 記錄專案成本。現金支付時傳票的成本分錄標上專案維度；賒帳時開立應付帳款。
pub async fn create_cost(ctx: &ModuleContext, c: &NewCost) -> ModuleResult<i64> {
    let (pid, pname, _) = project_id(ctx, &c.project).await?;
    let role = match c.kind.as_str() {
        "subcontract" => "subcontract_cost",
        "material" => "material_cost",
        "other" => "service_cost",
        _ => return Err(ModuleError::invalid("成本類別必須是 subcontract、material 或 other")),
    };
    if c.net <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let tax = c.tax.unwrap_or_else(|| vat(c.net));
    let mut tx = ctx.pool.begin().await?;
    let cost_acct = role_code(&mut *tx, role).await?;
    let input_tax = role_code(&mut *tx, "input_tax").await?;
    let cp: Option<i64> = match c.counterparty_code.as_deref().filter(|s| !s.is_empty()) {
        Some(code) => Some(
            sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ?")
                .bind(code)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ModuleError::not_found(format!("找不到廠商 {code}")))?,
        ),
        None => None,
    };
    let desc = format!("{pname} {}", c.description);
    let (entry_id, arap_no) = match c.payment.as_str() {
        "credit" => {
            let vendor = c.counterparty_code.clone().ok_or_else(|| ModuleError::invalid("賒帳必須指定廠商"))?;
            // 應付帳款的傳票由核心產生；專案歸屬記在本模組的成本紀錄
            let no = arap::create_document_in_tx(
                &mut tx,
                &NewDocument {
                    kind: DocKind::Payable,
                    counterparty_code: vendor,
                    doc_date: c.date,
                    due_date: c.date.checked_add_days(Days::new(30)).unwrap(),
                    description: desc.clone(),
                    invoice_no: c.invoice_no.clone(),
                    net: Money(c.net),
                    tax: Money(tax),
                    offset_account_code: cost_acct,
                    source: "services:cost".into(),
                },
            )
            .await?;
            let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut *tx).await?;
            (id, Some(no))
        }
        "cash" => {
            let cash = match &c.cash_account_code {
                Some(a) if !a.is_empty() => a.clone(),
                _ => role_code(&mut *tx, "cash").await?,
            };
            let mut lines = vec![L::debit(&cost_acct, Money(c.net)).dim(PROJECT_DIMENSION, &c.project)];
            if tax > 0 {
                lines.push(L::debit(&input_tax, Money(tax)));
            }
            lines.push(L::credit(&cash, Money(c.net + tax)));
            (post_in_tx(&mut tx, &JournalDraft::new(c.date, desc, "services:cost", lines)).await?.id, None)
        }
        _ => return Err(ModuleError::invalid("付款方式必須是 cash 或 credit")),
    };
    sqlx::query(
        "INSERT INTO svc_costs (cost_date, project_id, kind, description, counterparty_id, payment, net, tax, invoice_no, entry_id, arap_doc_no)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(c.date.to_string())
    .bind(pid)
    .bind(&c.kind)
    .bind(&c.description)
    .bind(cp)
    .bind(&c.payment)
    .bind(c.net)
    .bind(tax)
    .bind(c.invoice_no.as_deref())
    .bind(entry_id)
    .bind(&arap_no)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(entry_id)
}

// ---------------------------------------------------------------- 專案損益

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ProjectProfit {
    pub code: String,
    pub name: String,
    pub customer_name: String,
    pub budget: i64,
    /// 已請款收入（未稅）
    pub billed: i64,
    /// 已完成未請款（在製服務）
    pub unbilled: i64,
    /// 直接成本（未稅）
    pub costs: i64,
    /// 已請款毛利 = 已請款收入 − 直接成本
    pub margin: i64,
    pub hours: i64,
}

pub async fn project_report(ctx: &ModuleContext, to: Option<&str>) -> ModuleResult<Vec<ProjectProfit>> {
    let to = to.unwrap_or("9999-12-31");
    Ok(sqlx::query_as(
        "SELECT p.code, p.name, c.name AS customer_name, p.budget,
                COALESCE((SELECT SUM(net) FROM svc_invoices WHERE project_id = p.id AND bill_date <= ?1), 0) AS billed,
                COALESCE((SELECT SUM(amount) FROM svc_time_entries WHERE project_id = p.id AND invoice_id IS NULL AND work_date <= ?1), 0) AS unbilled,
                COALESCE((SELECT SUM(net) FROM svc_costs WHERE project_id = p.id AND cost_date <= ?1), 0) AS costs,
                COALESCE((SELECT SUM(net) FROM svc_invoices WHERE project_id = p.id AND bill_date <= ?1), 0)
                  - COALESCE((SELECT SUM(net) FROM svc_costs WHERE project_id = p.id AND cost_date <= ?1), 0) AS margin,
                COALESCE((SELECT SUM(quantity) FROM svc_time_entries WHERE project_id = p.id AND work_date <= ?1), 0) AS hours
         FROM svc_projects p JOIN counterparties c ON c.id = p.counterparty_id ORDER BY p.code",
    )
    .bind(to)
    .fetch_all(&ctx.pool)
    .await?)
}

//! 工程成本、估驗計價、保留款收回與支付。

use chrono::{Days, NaiveDate};
use erp_core::arap::{self, DocKind, NewDocument};
use erp_core::chart::role_code;
use erp_core::service::post_in_tx;
use erp_core::Money;
use erp_module_api::{JournalDraft, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::util::{category_role, clean_invoice, counterparty_id, div_round, next_no, project, push, push_dim, vat_round};

// ---------------------------------------------------------------- 工程成本

#[derive(Debug, Clone, Deserialize)]
pub struct NewCost {
    pub project: String,
    pub date: NaiveDate,
    /// material、subcontract、labor、equipment、other
    pub category: String,
    pub counterparty_code: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    /// 未稅金額
    pub net: i64,
    /// 未填時：有發票號碼以 5% 計算，否則為 0
    pub tax: Option<i64>,
    /// 對下包保留的款項（只限賒帳）
    #[serde(default)]
    pub retention: i64,
    pub cash_account_code: Option<String>,
    pub credit_days: Option<u64>,
    #[serde(default)]
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct CostRow {
    pub id: i64,
    pub doc_no: String,
    pub project_code: String,
    pub project_name: String,
    pub cost_date: String,
    pub category: String,
    pub counterparty_name: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    pub net: i64,
    pub tax: i64,
    pub deductible: bool,
    pub retention: i64,
    pub memo: String,
}

pub async fn costs(ctx: &ModuleContext, project: Option<&str>) -> ModuleResult<Vec<CostRow>> {
    Ok(sqlx::query_as(
        "SELECT k.id, k.doc_no, p.code AS project_code, p.name AS project_name, k.cost_date, k.category, c.name AS counterparty_name, k.payment,
                k.invoice_no, k.net, k.tax, k.deductible, k.retention, k.memo
         FROM con_costs k JOIN con_projects p ON p.id = k.project_id LEFT JOIN counterparties c ON c.id = k.counterparty_id
         WHERE ? IS NULL OR p.code = ? ORDER BY k.cost_date DESC, k.id DESC LIMIT 500",
    )
    .bind(project)
    .bind(project)
    .fetch_all(&ctx.pool)
    .await?)
}

/// 工程成本：借 工程成本（依類別，標上工程維度）、進項稅額；貸 現金或應付帳款（扣除保留款）、應付工程保留款。
pub async fn create_cost(ctx: &ModuleContext, c: &NewCost) -> ModuleResult<String> {
    if !matches!(c.payment.as_str(), "cash" | "credit") {
        return Err(ModuleError::invalid("付款方式必須是 cash 或 credit"));
    }
    let vendor = c.counterparty_code.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if c.payment == "credit" && vendor.is_none() {
        return Err(ModuleError::invalid("賒帳必須指定廠商或下包"));
    }
    if c.net <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let role = category_role(&c.category)?;
    let invoice_no = clean_invoice(&c.invoice_no);
    let tax = c.tax.unwrap_or(if invoice_no.is_some() { vat_round(c.net) } else { 0 });
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    let deductible = invoice_no.is_some() && tax > 0;
    let cost = if deductible { c.net } else { c.net + tax };
    if c.retention < 0 || (c.retention > 0 && (c.payment != "credit" || c.retention >= cost)) {
        return Err(ModuleError::invalid("保留款只限賒帳，且必須小於成本金額"));
    }
    let mut tx = ctx.pool.begin().await?;
    let p = project(&mut tx, &c.project).await?;
    if p.status == "completed" {
        return Err(ModuleError::invalid("工程已完工；保固期間的支出請用一般傳票記為費用"));
    }
    if c.date.to_string() < p.start_date {
        return Err(ModuleError::invalid(format!("日期不能早於開工日 {}", p.start_date)));
    }
    let cp_id = match vendor {
        Some(v) => Some(counterparty_id(&mut tx, v).await?),
        None => None,
    };
    let doc_no = next_no(&mut tx, "con_costs", "doc_no", "cost_date", "CC", c.date).await?;
    let acct = role_code(&mut *tx, role).await?;
    let input_tax = role_code(&mut *tx, "input_tax").await?;
    let desc = format!("{} 工程成本 {doc_no}", p.name);
    let mut arap_no = None;
    let entry_id = if c.payment == "credit" {
        let no = arap::create_document_in_tx(
            &mut tx,
            &NewDocument {
                kind: DocKind::Payable,
                counterparty_code: vendor.unwrap().to_string(),
                doc_date: c.date,
                due_date: c.date.checked_add_days(Days::new(c.credit_days.unwrap_or(30))).unwrap(),
                description: desc.clone(),
                invoice_no: invoice_no.clone(),
                net: Money(cost - c.retention),
                tax: Money(if deductible { tax } else { 0 }),
                offset_account_code: acct.clone(),
                source: "construction:cost".into(),
            },
        )
        .await?;
        let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut *tx).await?;
        if c.retention > 0 {
            let ret = role_code(&mut *tx, "con_retention_payable").await?;
            let mut lines = Vec::new();
            push_dim(&mut lines, &acct, c.retention, &doc_no, &p.code);
            push(&mut lines, &ret, -c.retention, &doc_no);
            post_in_tx(&mut tx, &JournalDraft::new(c.date, format!("{} 下包保留款 {doc_no}", p.name), "construction:cost", lines)).await?;
        }
        arap_no = Some(no);
        id
    } else {
        let cash = match &c.cash_account_code {
            Some(a) if !a.is_empty() => a.clone(),
            _ => role_code(&mut *tx, "cash").await?,
        };
        let mut lines = Vec::new();
        push_dim(&mut lines, &acct, cost, &doc_no, &p.code);
        if deductible {
            push(&mut lines, &input_tax, tax, &doc_no);
        }
        push(&mut lines, &cash, -(c.net + tax), &doc_no);
        post_in_tx(&mut tx, &JournalDraft::new(c.date, desc, "construction:cost", lines)).await?.id
    };
    sqlx::query(
        "INSERT INTO con_costs (doc_no, project_id, cost_date, category, counterparty_id, payment, invoice_no, net, tax, deductible, retention, entry_id, arap_doc_no, memo)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&doc_no)
    .bind(p.id)
    .bind(c.date.to_string())
    .bind(&c.category)
    .bind(cp_id)
    .bind(&c.payment)
    .bind(&invoice_no)
    .bind(cost)
    .bind(tax)
    .bind(deductible)
    .bind(c.retention)
    .bind(entry_id)
    .bind(&arap_no)
    .bind(c.memo.trim())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(doc_no)
}

// ---------------------------------------------------------------- 估驗計價

#[derive(Debug, Clone, Deserialize)]
pub struct NewBilling {
    pub project: String,
    pub date: NaiveDate,
    /// 本期估驗金額（未稅）
    pub amount: i64,
    pub invoice_no: Option<String>,
    pub tax: Option<i64>,
    /// 未填時依合約保留款比例計算
    pub retention: Option<i64>,
    pub credit_days: Option<u64>,
    #[serde(default)]
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BillingRow {
    pub id: i64,
    pub bill_no: String,
    pub project_code: String,
    pub project_name: String,
    pub seq: i64,
    pub bill_date: String,
    pub amount: i64,
    pub tax: i64,
    pub retention: i64,
    pub invoice_no: Option<String>,
    pub arap_doc_no: String,
    pub memo: String,
}

pub async fn billings(ctx: &ModuleContext, project: Option<&str>) -> ModuleResult<Vec<BillingRow>> {
    Ok(sqlx::query_as(
        "SELECT b.id, b.bill_no, p.code AS project_code, p.name AS project_name, b.seq, b.bill_date, b.amount, b.tax, b.retention, b.invoice_no, b.arap_doc_no, b.memo
         FROM con_billings b JOIN con_projects p ON p.id = b.project_id WHERE ? IS NULL OR p.code = ? ORDER BY b.bill_date DESC, b.id DESC",
    )
    .bind(project)
    .bind(project)
    .fetch_all(&ctx.pool)
    .await?)
}

/// 估驗請款：應收帳款＝估驗金額－保留款＋稅額（貸 合約負債、銷項稅額）；保留款另記 應收工程保留款。
pub async fn create_billing(ctx: &ModuleContext, b: &NewBilling) -> ModuleResult<String> {
    if b.amount <= 0 {
        return Err(ModuleError::invalid("估驗金額必須大於零"));
    }
    let mut tx = ctx.pool.begin().await?;
    let p = project(&mut tx, &b.project).await?;
    let (billed, seq): (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(amount), 0), COUNT(*) + 1 FROM con_billings WHERE project_id = ?")
        .bind(p.id)
        .fetch_one(&mut *tx)
        .await?;
    if billed + b.amount > p.contract_amount {
        return Err(ModuleError::invalid(format!(
            "累計估驗 {} 會超過合約金額 {}；有追加工程請先修改合約",
            Money(billed + b.amount),
            Money(p.contract_amount)
        )));
    }
    let retention = b.retention.unwrap_or_else(|| div_round(b.amount as i128 * p.retention_bp as i128, 10_000));
    if retention < 0 || retention >= b.amount {
        return Err(ModuleError::invalid("保留款必須小於估驗金額"));
    }
    let tax = b.tax.unwrap_or_else(|| vat_round(b.amount));
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    let invoice_no = clean_invoice(&b.invoice_no);
    let bill_no = next_no(&mut tx, "con_billings", "bill_no", "bill_date", "CB", b.date).await?;
    let liability = role_code(&mut *tx, "con_contract_liability").await?;
    let arap_no = arap::create_document_in_tx(
        &mut tx,
        &NewDocument {
            kind: DocKind::Receivable,
            counterparty_code: p.customer_code.clone(),
            doc_date: b.date,
            due_date: b.date.checked_add_days(Days::new(b.credit_days.unwrap_or(30))).unwrap(),
            description: format!("{} 第 {seq} 期估驗 {bill_no}", p.name),
            invoice_no: invoice_no.clone(),
            net: Money(b.amount - retention),
            tax: Money(tax),
            offset_account_code: liability.clone(),
            source: "construction:billing".into(),
        },
    )
    .await?;
    let entry_id = if retention > 0 {
        let rr = role_code(&mut *tx, "con_retention_receivable").await?;
        let mut lines = Vec::new();
        push_dim(&mut lines, &rr, retention, &bill_no, &p.code);
        push(&mut lines, &liability, -retention, &bill_no);
        Some(post_in_tx(&mut tx, &JournalDraft::new(b.date, format!("{} 第 {seq} 期業主保留款", p.name), "construction:billing", lines)).await?.id)
    } else {
        None
    };
    sqlx::query(
        "INSERT INTO con_billings (bill_no, project_id, seq, bill_date, amount, tax, retention, invoice_no, arap_doc_no, entry_id, memo) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&bill_no)
    .bind(p.id)
    .bind(seq)
    .bind(b.date.to_string())
    .bind(b.amount)
    .bind(tax)
    .bind(retention)
    .bind(&invoice_no)
    .bind(&arap_no)
    .bind(entry_id)
    .bind(b.memo.trim())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(bill_no)
}

// ---------------------------------------------------------------- 保留款

#[derive(Debug, Clone, Deserialize)]
pub struct NewRelease {
    /// receivable 向業主請回保留款；payable 支付下包保留款
    pub kind: String,
    pub project: String,
    pub date: NaiveDate,
    pub amount: i64,
    /// 支付下包時必填
    pub counterparty_code: Option<String>,
    pub credit_days: Option<u64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct RetentionRow {
    pub kind: String,
    pub project_code: String,
    pub project_name: String,
    pub counterparty_code: String,
    pub counterparty_name: String,
    pub held: i64,
    pub released: i64,
    pub outstanding: i64,
}

/// 保留款餘額：業主（應收）與各下包（應付）
pub async fn retentions(ctx: &ModuleContext) -> ModuleResult<Vec<RetentionRow>> {
    Ok(sqlx::query_as(
        "WITH held AS (
            SELECT 'receivable' AS kind, b.project_id, p.customer_id AS cp, SUM(b.retention) AS amt FROM con_billings b JOIN con_projects p ON p.id = b.project_id GROUP BY b.project_id
            UNION ALL
            SELECT 'payable', project_id, counterparty_id, SUM(retention) FROM con_costs WHERE retention > 0 GROUP BY project_id, counterparty_id),
          rel AS (SELECT kind, project_id, counterparty_id AS cp, SUM(amount) AS amt FROM con_retention_releases GROUP BY kind, project_id, counterparty_id)
         SELECT h.kind, p.code AS project_code, p.name AS project_name, c.code AS counterparty_code, c.name AS counterparty_name,
                h.amt AS held, COALESCE(r.amt, 0) AS released, h.amt - COALESCE(r.amt, 0) AS outstanding
         FROM held h JOIN con_projects p ON p.id = h.project_id JOIN counterparties c ON c.id = h.cp
         LEFT JOIN rel r ON r.kind = h.kind AND r.project_id = h.project_id AND r.cp = h.cp
         WHERE h.amt > 0 ORDER BY h.kind DESC, p.code, c.code",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 保留款到期：轉成一般應收（應付）單據，之後照一般收付款沖帳。
pub async fn release(ctx: &ModuleContext, r: &NewRelease) -> ModuleResult<String> {
    if r.amount <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let mut tx = ctx.pool.begin().await?;
    let p = project(&mut tx, &r.project).await?;
    let (kind, cp_code, role) = match r.kind.as_str() {
        "receivable" => (DocKind::Receivable, p.customer_code.clone(), "con_retention_receivable"),
        "payable" => (
            DocKind::Payable,
            r.counterparty_code.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ModuleError::invalid("請指定下包"))?.to_string(),
            "con_retention_payable",
        ),
        _ => return Err(ModuleError::invalid("kind 必須是 receivable 或 payable")),
    };
    let cp = counterparty_id(&mut tx, &cp_code).await?;
    let held: i64 = if r.kind == "receivable" {
        sqlx::query_scalar("SELECT COALESCE(SUM(retention), 0) FROM con_billings WHERE project_id = ?").bind(p.id).fetch_one(&mut *tx).await?
    } else {
        sqlx::query_scalar("SELECT COALESCE(SUM(retention), 0) FROM con_costs WHERE project_id = ? AND counterparty_id = ?").bind(p.id).bind(cp).fetch_one(&mut *tx).await?
    };
    let released: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_retention_releases WHERE kind = ? AND project_id = ? AND counterparty_id = ?")
        .bind(&r.kind)
        .bind(p.id)
        .bind(cp)
        .fetch_one(&mut *tx)
        .await?;
    if r.amount > held - released {
        return Err(ModuleError::invalid(format!("保留款餘額只有 {}", Money(held - released))));
    }
    let acct = role_code(&mut *tx, role).await?;
    let no = arap::create_document_in_tx(
        &mut tx,
        &NewDocument {
            kind,
            counterparty_code: cp_code,
            doc_date: r.date,
            due_date: r.date.checked_add_days(Days::new(r.credit_days.unwrap_or(30))).unwrap(),
            description: format!("{} 保留款{}", p.name, if r.kind == "receivable" { "請款" } else { "支付" }),
            invoice_no: None,
            net: Money(r.amount),
            tax: Money(0),
            offset_account_code: acct,
            source: "construction:retention".into(),
        },
    )
    .await?;
    sqlx::query("INSERT INTO con_retention_releases (kind, project_id, counterparty_id, release_date, amount, arap_doc_no) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&r.kind)
        .bind(p.id)
        .bind(cp)
        .bind(r.date.to_string())
        .bind(r.amount)
        .bind(&no)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(no)
}

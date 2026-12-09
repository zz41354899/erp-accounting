//! 完工比例法認列工程收入、合約資產與合約負債互抵、虧損性合約負債準備、完工結案。

use chrono::NaiveDate;
use erp_core::chart::role_code;
use erp_core::service::{post_in_tx, Tx};
use erp_module_api::{JournalDraft, ModuleContext, ModuleError, ModuleResult};
use serde::Serialize;

use crate::util::{div_round, project, push, push_dim};

#[derive(Debug, Clone, Serialize)]
pub struct Recognition {
    pub project: String,
    pub name: String,
    pub as_of: NaiveDate,
    pub pct_bp: i64,
    pub cum_cost: i64,
    pub est_cost: i64,
    pub cum_revenue: i64,
    pub revenue: i64,
    pub provision: i64,
    pub provision_change: i64,
    /// 實際成本已超過預估總成本，比例以 100% 計，應修正預估
    pub over_estimate: bool,
    pub posted: bool,
}

async fn recognize_in_tx(tx: &mut Tx<'_>, code: &str, as_of: NaiveDate, final_: bool) -> ModuleResult<Recognition> {
    let p = project(tx, code).await?;
    if p.status == "completed" {
        return Err(ModuleError::invalid(format!("{} 已完工結案", p.name)));
    }
    let d = as_of.to_string();
    if d < p.start_date {
        return Err(ModuleError::invalid(format!("{} 認列日不能早於開工日", p.name)));
    }
    let last: Option<(String, i64, i64, i64)> =
        sqlx::query_as("SELECT as_of, cum_revenue, cum_offset, provision FROM con_recognitions WHERE project_id = ? ORDER BY id DESC LIMIT 1")
            .bind(p.id)
            .fetch_optional(&mut **tx)
            .await?;
    let (last_rev, last_off, last_prov) = match &last {
        Some((ld, r, o, v)) => {
            if d < *ld {
                return Err(ModuleError::invalid(format!("{} 上次認列日為 {ld}，不能認列更早的日期", p.name)));
            }
            (*r, *o, *v)
        }
        None => (0, 0, 0),
    };
    let est: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_budgets WHERE project_id = ?").bind(p.id).fetch_one(&mut **tx).await?;
    let cum_cost: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(net), 0) FROM con_costs WHERE project_id = ? AND cost_date <= ?")
        .bind(p.id)
        .bind(&d)
        .fetch_one(&mut **tx)
        .await?;
    let cum_billed: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(amount), 0) FROM con_billings WHERE project_id = ? AND bill_date <= ?")
        .bind(p.id)
        .bind(&d)
        .fetch_one(&mut **tx)
        .await?;
    let contract = p.contract_amount;
    let over_estimate = !final_ && cum_cost > est;
    let (pct_bp, cum_revenue) = if final_ {
        (10_000, contract)
    } else {
        if est <= 0 {
            return Err(ModuleError::invalid(format!("{} 尚未設定預算（預估總成本），無法計算完工比例", p.name)));
        }
        let done = cum_cost.min(est);
        (div_round(done as i128 * 10_000, est as i128), div_round(contract as i128 * done as i128, est as i128))
    };
    if final_ && cum_billed != contract {
        return Err(ModuleError::invalid(format!("{} 累計估驗金額與合約金額不同，請先完成最後一期估驗或修改合約", p.name)));
    }
    // 預估虧損立即認列：負債準備＝預估總損失－已透過收入成本認列的損失
    let provision = if final_ || est <= contract { 0 } else { ((est - contract) - (cum_cost - cum_revenue)).max(0) };
    let revenue = cum_revenue - last_rev;
    let offset = cum_revenue.min(cum_billed);
    let offset_change = offset - last_off;
    let provision_change = provision - last_prov;

    let mut lines = Vec::new();
    if revenue != 0 || offset_change != 0 || provision_change != 0 {
        let asset = role_code(&mut **tx, "con_contract_asset").await?;
        let liability = role_code(&mut **tx, "con_contract_liability").await?;
        let rev_acct = role_code(&mut **tx, "con_revenue").await?;
        let memo = format!("{} {}%", p.code, pct_bp as f64 / 100.0);
        push(&mut lines, &asset, revenue, &memo);
        push_dim(&mut lines, &rev_acct, -revenue, &memo, &p.code);
        push(&mut lines, &liability, offset_change, &memo);
        push(&mut lines, &asset, -offset_change, &memo);
        if provision_change != 0 {
            let loss = role_code(&mut **tx, "con_loss").await?;
            let prov = role_code(&mut **tx, "con_loss_provision").await?;
            push_dim(&mut lines, &loss, provision_change, &memo, &p.code);
            push(&mut lines, &prov, -provision_change, &memo);
        }
    }
    let entry_id = if lines.is_empty() {
        None
    } else {
        let desc = if final_ { format!("{} 完工認列工程收入", p.name) } else { format!("{} 依完工比例認列工程收入", p.name) };
        Some(post_in_tx(tx, &JournalDraft::new(as_of, desc, "construction:recognition", lines)).await?.id)
    };
    if entry_id.is_some() || last.is_none() || final_ {
        sqlx::query(
            "INSERT INTO con_recognitions (project_id, as_of, contract_amount, est_cost, cum_cost, pct_bp, cum_revenue, cum_billed, cum_offset, provision, entry_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(p.id)
        .bind(&d)
        .bind(contract)
        .bind(est)
        .bind(cum_cost)
        .bind(pct_bp)
        .bind(cum_revenue)
        .bind(cum_billed)
        .bind(offset)
        .bind(provision)
        .bind(entry_id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(Recognition {
        project: p.code,
        name: p.name,
        as_of,
        pct_bp,
        cum_cost,
        est_cost: est,
        cum_revenue,
        revenue,
        provision,
        provision_change,
        over_estimate,
        posted: entry_id.is_some(),
    })
}

/// 認列指定工程；未指定時認列所有施工中的工程（通常在月底關帳前執行）。
pub async fn recognize(ctx: &ModuleContext, code: Option<&str>, as_of: NaiveDate) -> ModuleResult<Vec<Recognition>> {
    let codes: Vec<String> = match code {
        Some(c) => vec![c.to_string()],
        None => sqlx::query_scalar("SELECT code FROM con_projects WHERE status = 'active' AND start_date <= ? ORDER BY code")
            .bind(as_of.to_string())
            .fetch_all(&ctx.pool)
            .await?,
    };
    let mut tx = ctx.pool.begin().await?;
    let mut out = Vec::new();
    for c in codes {
        out.push(recognize_in_tx(&mut tx, &c, as_of, false).await?);
    }
    tx.commit().await?;
    Ok(out)
}

/// 完工結案：收入認列到合約總價，合約資產與合約負債互抵歸零，負債準備迴轉。
pub async fn complete(ctx: &ModuleContext, code: &str, date: NaiveDate) -> ModuleResult<Recognition> {
    let mut tx = ctx.pool.begin().await?;
    let r = recognize_in_tx(&mut tx, code, date, true).await?;
    sqlx::query("UPDATE con_projects SET status = 'completed', completed_date = ? WHERE code = ?").bind(date.to_string()).bind(code).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(r)
}

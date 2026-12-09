//! 工單：開立、領料、報工（直接人工與製造費用依工時分攤）、完工入庫結案。

use std::collections::BTreeSet;

use chrono::NaiveDate;
use erp_core::chart::role_code;
use erp_core::service::{post_in_tx, Tx};
use erp_module_api::{JournalDraft, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::ops::{next_no, push};
use crate::stock::{self, div_round, qty_from, setting_i64, QTY_SCALE};

#[derive(Debug, Clone, Deserialize)]
pub struct NewWorkOrder {
    pub date: NaiveDate,
    pub product: String,
    pub qty: f64,
    #[serde(default)]
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct WorkOrder {
    pub id: i64,
    pub wo_no: String,
    pub product_code: String,
    pub product_name: String,
    pub unit: String,
    pub planned_qty: f64,
    pub open_date: String,
    pub status: String,
    pub closed_date: Option<String>,
    pub good_qty: Option<f64>,
    pub scrap_qty: Option<f64>,
    pub hours: f64,
    pub material: i64,
    pub labor: i64,
    pub overhead: i64,
    /// 累計投入成本（完工前即在製品餘額）
    pub total: i64,
    /// 完工單位成本
    pub unit_cost: Option<i64>,
    pub memo: String,
}

const WO_SELECT: &str = "SELECT w.id, w.wo_no, p.code AS product_code, p.name AS product_name, p.unit,
        w.planned_qty / 1000.0 AS planned_qty, w.open_date, w.status, w.closed_date,
        w.good_qty / 1000.0 AS good_qty, w.scrap_qty / 1000.0 AS scrap_qty,
        COALESCE(c.hours, 0) / 1000.0 AS hours, COALESCE(c.material, 0) AS material, COALESCE(c.labor, 0) AS labor,
        COALESCE(c.overhead, 0) AS overhead, COALESCE(c.material + c.labor + c.overhead, 0) AS total,
        CASE WHEN w.good_qty > 0 THEN CAST(ROUND((c.material + c.labor + c.overhead) * 1000.0 / w.good_qty) AS INTEGER) END AS unit_cost,
        w.memo
    FROM mfg_work_orders w JOIN mfg_items p ON p.id = w.product_id
    LEFT JOIN (SELECT wo_id, SUM(hours) AS hours, SUM(material) AS material, SUM(labor) AS labor, SUM(overhead) AS overhead
               FROM mfg_wo_costs WHERE kind <> 'complete' GROUP BY wo_id) c ON c.wo_id = w.id";

pub async fn list(ctx: &ModuleContext, status: Option<&str>) -> ModuleResult<Vec<WorkOrder>> {
    Ok(sqlx::query_as(&format!("{WO_SELECT} WHERE ? IS NULL OR w.status = ? ORDER BY w.status DESC, w.open_date DESC, w.id DESC LIMIT 500"))
        .bind(status)
        .bind(status)
        .fetch_all(&ctx.pool)
        .await?)
}

pub async fn create(ctx: &ModuleContext, w: &NewWorkOrder) -> ModuleResult<String> {
    let q = qty_from(w.qty);
    if q <= 0 {
        return Err(ModuleError::invalid("預計生產數量必須大於零"));
    }
    let mut tx = ctx.pool.begin().await?;
    let p = stock::item(&mut tx, &w.product).await?;
    if p.kind != "finished" {
        return Err(ModuleError::invalid(format!("{} 不是製成品", p.name)));
    }
    let wo_no = next_no(&mut tx, "mfg_work_orders", "open_date", "WO", w.date).await?;
    sqlx::query("INSERT INTO mfg_work_orders (wo_no, product_id, planned_qty, open_date, memo) VALUES (?, ?, ?, ?, ?)")
        .bind(&wo_no)
        .bind(p.id)
        .bind(q)
        .bind(w.date.to_string())
        .bind(w.memo.trim())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(wo_no)
}

async fn open_wo(tx: &mut Tx<'_>, wo_no: &str, date: NaiveDate) -> ModuleResult<(i64, i64, i64)> {
    let r: Option<(i64, i64, i64, String, String)> =
        sqlx::query_as("SELECT id, product_id, planned_qty, status, open_date FROM mfg_work_orders WHERE wo_no = ?").bind(wo_no).fetch_optional(&mut **tx).await?;
    let (id, pid, planned, status, open) = r.ok_or_else(|| ModuleError::not_found(format!("找不到工單 {wo_no}")))?;
    if status != "open" {
        return Err(ModuleError::invalid(format!("工單 {wo_no} 已結案")));
    }
    if date.to_string() < open {
        return Err(ModuleError::invalid(format!("日期不能早於工單開立日 {open}")));
    }
    Ok((id, pid, planned))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssueLine {
    pub material: String,
    pub qty: f64,
}

/// 依 BOM 與數量建議的領料明細
pub async fn suggest_issue(ctx: &ModuleContext, wo_no: &str) -> ModuleResult<Vec<IssueLine>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT m.code, b.qty * w.planned_qty / 1000 - COALESCE((SELECT SUM(il.qty) FROM mfg_issue_lines il JOIN mfg_wo_costs c ON c.id = il.cost_id
                                                                 WHERE c.wo_id = w.id AND il.item_id = m.id), 0)
         FROM mfg_work_orders w JOIN mfg_bom b ON b.product_id = w.product_id JOIN mfg_items m ON m.id = b.material_id
         WHERE w.wo_no = ? ORDER BY m.code",
    )
    .bind(wo_no)
    .fetch_all(&ctx.pool)
    .await?;
    Ok(rows.into_iter().filter(|(_, q)| *q > 0).map(|(m, q)| IssueLine { material: m, qty: q as f64 / QTY_SCALE as f64 }).collect())
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewIssue {
    pub wo_no: String,
    pub date: NaiveDate,
    /// 未填時依 BOM × 預計數量扣除已領數量
    pub lines: Option<Vec<IssueLine>>,
    #[serde(default)]
    pub memo: String,
}

/// 領料：借 在製品、貸 原料（移動平均成本）。
pub async fn issue(ctx: &ModuleContext, i: &NewIssue) -> ModuleResult<(String, i64)> {
    let lines = match &i.lines {
        Some(l) if !l.is_empty() => l.clone(),
        _ => suggest_issue(ctx, &i.wo_no).await?,
    };
    if lines.is_empty() {
        return Err(ModuleError::invalid("沒有要領用的原料（物料清單未設定或已全部領完）"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (wo_id, _, _) = open_wo(&mut tx, &i.wo_no, i.date).await?;
    let ref_no = next_no(&mut tx, "mfg_wo_costs", "event_date", "MI", i.date).await?;
    let date = i.date.to_string();
    let mut total = 0;
    let mut issued = Vec::new();
    let mut seen = BTreeSet::new();
    for l in &lines {
        let q = qty_from(l.qty);
        if q <= 0 {
            return Err(ModuleError::invalid(format!("{} 領料數量必須大於零", l.material)));
        }
        if !seen.insert(l.material.trim().to_string()) {
            return Err(ModuleError::invalid(format!("原料 {} 重複", l.material)));
        }
        let it = stock::item(&mut tx, &l.material).await?;
        if it.kind != "material" {
            return Err(ModuleError::invalid(format!("{} 不是原料", it.name)));
        }
        let moved = stock::apply(&mut tx, &it, &date, "issue", &ref_no, -q, None).await?;
        total += -moved;
        issued.push((it.id, q, -moved));
    }
    let wip = role_code(&mut *tx, "mfg_wip").await?;
    let mat = role_code(&mut *tx, "mfg_material").await?;
    let mut jl = Vec::new();
    push(&mut jl, &wip, total, &i.wo_no);
    push(&mut jl, &mat, -total, &i.wo_no);
    let entry_id = if jl.is_empty() { None } else { Some(post_in_tx(&mut tx, &JournalDraft::new(i.date, format!("工單領料 {} {ref_no}", i.wo_no), "manufacturing:issue", jl)).await?.id) };
    let cid: i64 = sqlx::query_scalar("INSERT INTO mfg_wo_costs (wo_id, event_date, kind, ref_no, material, entry_id, memo) VALUES (?, ?, 'material', ?, ?, ?, ?) RETURNING id")
        .bind(wo_id)
        .bind(&date)
        .bind(&ref_no)
        .bind(total)
        .bind(entry_id)
        .bind(i.memo.trim())
        .fetch_one(&mut *tx)
        .await?;
    for (iid, q, c) in issued {
        sqlx::query("INSERT INTO mfg_issue_lines (cost_id, item_id, qty, cost) VALUES (?, ?, ?, ?)").bind(cid).bind(iid).bind(q).bind(c).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok((ref_no, total))
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewLabor {
    pub wo_no: String,
    pub date: NaiveDate,
    pub hours: f64,
    #[serde(default)]
    pub memo: String,
}

/// 報工：依工時 × 分攤率，借 在製品；貸 已分攤直接人工、已分攤製造費用。
/// 實際薪資與製造費用照常記入直接人工、製造費用科目，兩者差額即為多（少）分攤，留在製造成本。
pub async fn labor(ctx: &ModuleContext, l: &NewLabor) -> ModuleResult<(String, i64, i64)> {
    let h = qty_from(l.hours);
    if h <= 0 {
        return Err(ModuleError::invalid("工時必須大於零"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (wo_id, _, _) = open_wo(&mut tx, &l.wo_no, l.date).await?;
    let lr = setting_i64(&mut tx, "mfg_labor_rate").await?;
    let or = setting_i64(&mut tx, "mfg_overhead_rate").await?;
    if lr == 0 && or == 0 {
        return Err(ModuleError::invalid("請先設定每工時人工成本與製造費用分攤率"));
    }
    let labor = div_round(lr as i128 * h as i128, QTY_SCALE as i128);
    let overhead = div_round(or as i128 * h as i128, QTY_SCALE as i128);
    let ref_no = next_no(&mut tx, "mfg_wo_costs", "event_date", "WL", l.date).await?;
    let wip = role_code(&mut *tx, "mfg_wip").await?;
    let la = role_code(&mut *tx, "mfg_labor_applied").await?;
    let oa = role_code(&mut *tx, "mfg_overhead_applied").await?;
    let mut jl = Vec::new();
    push(&mut jl, &wip, labor + overhead, &l.wo_no);
    push(&mut jl, &la, -labor, &l.wo_no);
    push(&mut jl, &oa, -overhead, &l.wo_no);
    let entry = post_in_tx(&mut tx, &JournalDraft::new(l.date, format!("工單報工 {} {} 小時", l.wo_no, l.hours), "manufacturing:labor", jl)).await?;
    sqlx::query("INSERT INTO mfg_wo_costs (wo_id, event_date, kind, ref_no, hours, labor, overhead, entry_id, memo) VALUES (?, ?, 'labor', ?, ?, ?, ?, ?, ?)")
        .bind(wo_id)
        .bind(l.date.to_string())
        .bind(&ref_no)
        .bind(h)
        .bind(labor)
        .bind(overhead)
        .bind(entry.id)
        .bind(l.memo.trim())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((ref_no, labor, overhead))
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewCompletion {
    pub wo_no: String,
    pub date: NaiveDate,
    /// 良品數量
    pub good_qty: f64,
    #[serde(default)]
    pub scrap_qty: f64,
    #[serde(default)]
    pub memo: String,
}

/// 完工入庫並結案：工單全部累計成本由良品吸收，借 製成品、貸 在製品。
pub async fn complete(ctx: &ModuleContext, c: &NewCompletion) -> ModuleResult<(i64, i64)> {
    let good = qty_from(c.good_qty);
    let scrap = qty_from(c.scrap_qty);
    if good <= 0 || scrap < 0 {
        return Err(ModuleError::invalid("良品數量必須大於零，報廢數量不能為負"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (wo_id, pid, _) = open_wo(&mut tx, &c.wo_no, c.date).await?;
    let (material, labor, overhead): (i64, i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(material),0), COALESCE(SUM(labor),0), COALESCE(SUM(overhead),0) FROM mfg_wo_costs WHERE wo_id = ?")
            .bind(wo_id)
            .fetch_one(&mut *tx)
            .await?;
    let total = material + labor + overhead;
    if total <= 0 {
        return Err(ModuleError::invalid("工單尚未領料或報工，沒有成本可以轉入製成品"));
    }
    let p = stock::item_by_id(&mut tx, pid).await?;
    let date = c.date.to_string();
    stock::apply(&mut tx, &p, &date, "complete", &c.wo_no, good, Some(total)).await?;
    let fg = role_code(&mut *tx, "mfg_finished").await?;
    let wip = role_code(&mut *tx, "mfg_wip").await?;
    let mut jl = Vec::new();
    push(&mut jl, &fg, total, &c.wo_no);
    push(&mut jl, &wip, -total, &c.wo_no);
    let entry = post_in_tx(&mut tx, &JournalDraft::new(c.date, format!("完工入庫 {} {} {}{}", c.wo_no, p.name, c.good_qty, p.unit), "manufacturing:complete", jl)).await?;
    sqlx::query("INSERT INTO mfg_wo_costs (wo_id, event_date, kind, ref_no, material, labor, overhead, entry_id, memo) VALUES (?, ?, 'complete', ?, ?, ?, ?, ?, ?)")
        .bind(wo_id)
        .bind(&date)
        .bind(&c.wo_no)
        .bind(-material)
        .bind(-labor)
        .bind(-overhead)
        .bind(entry.id)
        .bind(c.memo.trim())
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE mfg_work_orders SET status = 'closed', closed_date = ?, good_qty = ?, scrap_qty = ?, entry_id = ? WHERE id = ?")
        .bind(&date)
        .bind(good)
        .bind(scrap)
        .bind(entry.id)
        .bind(wo_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((total, div_round(total as i128 * QTY_SCALE as i128, good as i128)))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct CostEvent {
    pub event_date: String,
    pub kind: String,
    pub ref_no: String,
    pub hours: f64,
    pub material: i64,
    pub labor: i64,
    pub overhead: i64,
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct IssuedMaterial {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub qty: f64,
    pub cost: i64,
    /// 依 BOM 的標準用量（預計數量）
    pub std_qty: f64,
}

pub async fn detail(ctx: &ModuleContext, wo_no: &str) -> ModuleResult<serde_json::Value> {
    let wo: WorkOrder = sqlx::query_as(&format!("{WO_SELECT} WHERE w.wo_no = ?"))
        .bind(wo_no)
        .fetch_optional(&ctx.pool)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到工單 {wo_no}")))?;
    let events: Vec<CostEvent> = sqlx::query_as(
        "SELECT c.event_date, c.kind, c.ref_no, c.hours / 1000.0 AS hours, c.material, c.labor, c.overhead, c.memo
         FROM mfg_wo_costs c JOIN mfg_work_orders w ON w.id = c.wo_id WHERE w.wo_no = ? ORDER BY c.id",
    )
    .bind(wo_no)
    .fetch_all(&ctx.pool)
    .await?;
    // 實際領用與標準用量（標準用量以良品數，未完工則以預計數量）
    let materials: Vec<IssuedMaterial> = sqlx::query_as(
        "WITH w AS (SELECT id, product_id, COALESCE(good_qty, planned_qty) AS base FROM mfg_work_orders WHERE wo_no = ?),
              used AS (SELECT il.item_id, SUM(il.qty) AS qty, SUM(il.cost) AS cost FROM mfg_issue_lines il JOIN mfg_wo_costs c ON c.id = il.cost_id
                       WHERE c.wo_id = (SELECT id FROM w) GROUP BY il.item_id),
              std AS (SELECT b.material_id AS item_id, b.qty * (SELECT base FROM w) / 1000 AS qty FROM mfg_bom b WHERE b.product_id = (SELECT product_id FROM w)),
              ids AS (SELECT item_id FROM used UNION SELECT item_id FROM std)
         SELECT m.code, m.name, m.unit, COALESCE(u.qty, 0) / 1000.0 AS qty, COALESCE(u.cost, 0) AS cost, COALESCE(s.qty, 0) / 1000.0 AS std_qty
         FROM ids JOIN mfg_items m ON m.id = ids.item_id LEFT JOIN used u ON u.item_id = ids.item_id LEFT JOIN std s ON s.item_id = ids.item_id
         ORDER BY m.code",
    )
    .bind(wo_no)
    .fetch_all(&ctx.pool)
    .await?;
    Ok(serde_json::json!({"order": wo, "events": events, "materials": materials}))
}

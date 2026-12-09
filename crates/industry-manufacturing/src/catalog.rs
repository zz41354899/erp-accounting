//! 料件、物料清單（BOM）、分攤率設定、標準成本。

use std::collections::BTreeSet;

use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::stock::{div_round, qty_from, QTY_SCALE};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ItemRow {
    pub id: i64,
    /// 與買賣業商品一致的欄位名稱，開帳精靈共用
    pub sku: String,
    pub name: String,
    pub kind: String,
    pub unit: String,
    pub sale_price: i64,
    pub std_hours: f64,
    pub is_active: bool,
    pub stock_milli: i64,
    pub stock_qty: f64,
    pub stock_cost: i64,
    /// 每單位平均成本
    pub unit_cost: i64,
}

pub async fn items(ctx: &ModuleContext, kind: Option<&str>) -> ModuleResult<Vec<ItemRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT i.id, i.code AS sku, i.name, i.kind, i.unit, i.sale_price, i.std_hours / {QTY_SCALE}.0 AS std_hours, i.is_active,
                COALESCE(m.balance_qty, 0) AS stock_milli,
                COALESCE(m.balance_qty, 0) / {QTY_SCALE}.0 AS stock_qty,
                COALESCE(m.balance_cost, 0) AS stock_cost,
                CASE WHEN COALESCE(m.balance_qty, 0) > 0 THEN CAST(ROUND(m.balance_cost * {QTY_SCALE}.0 / m.balance_qty) AS INTEGER)
                     ELSE COALESCE((SELECT CAST(ROUND(cost_amount * {QTY_SCALE}.0 / qty) AS INTEGER) FROM mfg_stock_moves p
                                    WHERE p.item_id = i.id AND p.kind IN ('purchase','opening','complete') AND p.qty > 0 ORDER BY p.id DESC LIMIT 1), 0) END AS unit_cost
         FROM mfg_items i
         LEFT JOIN mfg_stock_moves m ON m.id = (SELECT MAX(id) FROM mfg_stock_moves WHERE item_id = i.id)
         WHERE ? IS NULL OR i.kind = ?
         ORDER BY i.kind DESC, i.code"
    ))
    .bind(kind)
    .bind(kind)
    .fetch_all(&ctx.pool)
    .await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewItem {
    #[serde(alias = "sku")]
    pub code: String,
    pub name: String,
    /// material 原料、finished 製成品；開帳精靈未填時視為原料
    #[serde(default = "material")]
    pub kind: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub sale_price: i64,
    #[serde(default)]
    pub std_hours: f64,
}

fn material() -> String {
    "material".into()
}

pub async fn create_item(ctx: &ModuleContext, i: &NewItem) -> ModuleResult<i64> {
    if i.code.trim().is_empty() || i.name.trim().is_empty() {
        return Err(ModuleError::invalid("料件代碼與名稱必填"));
    }
    if !matches!(i.kind.as_str(), "material" | "finished") {
        return Err(ModuleError::invalid("料件類別必須是 material（原料）或 finished（製成品）"));
    }
    if i.sale_price < 0 || i.std_hours < 0.0 {
        return Err(ModuleError::invalid("售價與標準工時不能為負"));
    }
    let unit = if i.unit.trim().is_empty() { if i.kind == "finished" { "個" } else { "公斤" } } else { i.unit.trim() };
    Ok(sqlx::query_scalar("INSERT INTO mfg_items (code, name, kind, unit, sale_price, std_hours) VALUES (?, ?, ?, ?, ?, ?) RETURNING id")
        .bind(i.code.trim())
        .bind(i.name.trim())
        .bind(&i.kind)
        .bind(unit)
        .bind(i.sale_price)
        .bind(qty_from(i.std_hours))
        .fetch_one(&ctx.pool)
        .await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ItemUpdate {
    pub code: String,
    pub name: Option<String>,
    pub sale_price: Option<i64>,
    pub std_hours: Option<f64>,
    pub is_active: Option<bool>,
}

pub async fn update_item(ctx: &ModuleContext, u: &ItemUpdate) -> ModuleResult<()> {
    if u.sale_price.is_some_and(|p| p < 0) || u.std_hours.is_some_and(|h| h < 0.0) {
        return Err(ModuleError::invalid("售價與標準工時不能為負"));
    }
    let r = sqlx::query(
        "UPDATE mfg_items SET name = COALESCE(?, name), sale_price = COALESCE(?, sale_price), std_hours = COALESCE(?, std_hours), is_active = COALESCE(?, is_active) WHERE code = ?",
    )
    .bind(u.name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(u.sale_price)
    .bind(u.std_hours.map(qty_from))
    .bind(u.is_active)
    .bind(&u.code)
    .execute(&ctx.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(ModuleError::not_found(format!("找不到料件 {}", u.code)));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct BomLine {
    pub material: String,
    #[serde(default)]
    #[sqlx(default)]
    pub material_name: String,
    #[serde(default)]
    #[sqlx(default)]
    pub unit: String,
    /// 每 1 單位製成品用量（顯示單位）
    pub qty: f64,
}

pub async fn bom(ctx: &ModuleContext, product: &str) -> ModuleResult<Vec<BomLine>> {
    Ok(sqlx::query_as(&format!(
        "SELECT m.code AS material, m.name AS material_name, m.unit, b.qty / {QTY_SCALE}.0 AS qty
         FROM mfg_bom b JOIN mfg_items p ON p.id = b.product_id JOIN mfg_items m ON m.id = b.material_id
         WHERE p.code = ? ORDER BY m.code"
    ))
    .bind(product)
    .fetch_all(&ctx.pool)
    .await?)
}

/// 設定物料清單（整份取代）。已開立的工單不受影響。
pub async fn set_bom(ctx: &ModuleContext, product: &str, lines: &[BomLine]) -> ModuleResult<()> {
    let mut tx = ctx.pool.begin().await?;
    let p: Option<(i64, String)> = sqlx::query_as("SELECT id, kind FROM mfg_items WHERE code = ?").bind(product).fetch_optional(&mut *tx).await?;
    let (pid, kind) = p.ok_or_else(|| ModuleError::not_found(format!("找不到料件 {product}")))?;
    if kind != "finished" {
        return Err(ModuleError::invalid("只有製成品可以設定物料清單"));
    }
    sqlx::query("DELETE FROM mfg_bom WHERE product_id = ?").bind(pid).execute(&mut *tx).await?;
    let mut seen = BTreeSet::new();
    for l in lines {
        let q = qty_from(l.qty);
        if q <= 0 {
            return Err(ModuleError::invalid(format!("{} 用量必須大於零", l.material)));
        }
        if !seen.insert(l.material.trim().to_string()) {
            return Err(ModuleError::invalid(format!("原料 {} 重複", l.material)));
        }
        let m: Option<(i64, String)> = sqlx::query_as("SELECT id, kind FROM mfg_items WHERE code = ?").bind(l.material.trim()).fetch_optional(&mut *tx).await?;
        let (mid, mkind) = m.ok_or_else(|| ModuleError::not_found(format!("找不到原料 {}", l.material)))?;
        if mkind != "material" {
            return Err(ModuleError::invalid(format!("{} 不是原料", l.material)));
        }
        sqlx::query("INSERT INTO mfg_bom (product_id, material_id, qty) VALUES (?, ?, ?)").bind(pid).bind(mid).bind(q).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rates {
    /// 每工時直接人工成本
    pub labor_rate: i64,
    /// 每工時製造費用分攤率
    pub overhead_rate: i64,
}

pub async fn rates(ctx: &ModuleContext) -> ModuleResult<Rates> {
    let get = |k: &'static str| async move { erp_core::settings::get(&ctx.pool, k).await.map(|v| v.and_then(|s| s.parse().ok()).unwrap_or(0)) };
    Ok(Rates { labor_rate: get("mfg_labor_rate").await?, overhead_rate: get("mfg_overhead_rate").await? })
}

pub async fn set_rates(ctx: &ModuleContext, r: &Rates) -> ModuleResult<()> {
    if r.labor_rate < 0 || r.overhead_rate < 0 {
        return Err(ModuleError::invalid("分攤率不能為負"));
    }
    erp_core::settings::set(&ctx.pool, "mfg_labor_rate", &r.labor_rate.to_string()).await?;
    erp_core::settings::set(&ctx.pool, "mfg_overhead_rate", &r.overhead_rate.to_string()).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct StdCost {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub sale_price: i64,
    /// 每單位標準成本：原料（依目前平均成本）、人工、製造費用
    pub material: i64,
    pub labor: i64,
    pub overhead: i64,
    pub total: i64,
    /// 毛利率（萬分比）
    pub margin_bp: Option<i64>,
    pub has_bom: bool,
}

/// 依 BOM、目前原料平均成本與分攤率估算的每單位標準成本。
pub async fn std_costs(ctx: &ModuleContext) -> ModuleResult<Vec<StdCost>> {
    let all = items(ctx, None).await?;
    let r = rates(ctx).await?;
    let unit_cost: std::collections::HashMap<i64, i64> = all.iter().map(|i| (i.id, i.unit_cost)).collect();
    let mut out = Vec::new();
    for p in all.iter().filter(|i| i.kind == "finished") {
        let lines: Vec<(i64, i64)> = sqlx::query_as("SELECT material_id, qty FROM mfg_bom WHERE product_id = ?").bind(p.id).fetch_all(&ctx.pool).await?;
        let material: i64 = lines.iter().map(|(m, q)| div_round(unit_cost.get(m).copied().unwrap_or(0) as i128 * *q as i128, QTY_SCALE as i128)).sum();
        let hours = qty_from(p.std_hours);
        let labor = div_round(r.labor_rate as i128 * hours as i128, QTY_SCALE as i128);
        let overhead = div_round(r.overhead_rate as i128 * hours as i128, QTY_SCALE as i128);
        let total = material + labor + overhead;
        out.push(StdCost {
            code: p.sku.clone(),
            name: p.name.clone(),
            unit: p.unit.clone(),
            sale_price: p.sale_price,
            material,
            labor,
            overhead,
            total,
            margin_bp: (p.sale_price > 0).then(|| div_round((p.sale_price - total) as i128 * 10_000, p.sale_price as i128)),
            has_bom: !lines.is_empty(),
        });
    }
    Ok(out)
}

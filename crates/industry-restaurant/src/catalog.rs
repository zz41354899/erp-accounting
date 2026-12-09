//! 食材、菜單品項、食譜、付款方式。

use std::collections::BTreeSet;

use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::stock::{split_inclusive, QTY_SCALE};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Ingredient {
    pub id: i64,
    /// 與買賣業商品一致的欄位名稱，開帳精靈共用
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub is_active: bool,
    /// 結存數量（千分之一單位）
    pub stock_milli: i64,
    /// 結存數量（顯示用）
    pub stock_qty: f64,
    pub stock_cost: i64,
    /// 每單位平均成本
    pub unit_cost: i64,
}

pub async fn ingredients(ctx: &ModuleContext) -> ModuleResult<Vec<Ingredient>> {
    Ok(sqlx::query_as(&format!(
        "SELECT i.id, i.code AS sku, i.name, i.unit, i.is_active,
                COALESCE(m.balance_qty, 0) AS stock_milli,
                COALESCE(m.balance_qty, 0) / {QTY_SCALE}.0 AS stock_qty,
                COALESCE(m.balance_cost, 0) AS stock_cost,
                CASE WHEN COALESCE(m.balance_qty, 0) > 0 THEN CAST(ROUND(m.balance_cost * {QTY_SCALE}.0 / m.balance_qty) AS INTEGER)
                     ELSE COALESCE((SELECT CAST(ROUND(cost_amount * {QTY_SCALE}.0 / qty) AS INTEGER) FROM rst_stock_moves p
                                    WHERE p.ingredient_id = i.id AND p.kind IN ('purchase','opening') AND p.qty > 0 ORDER BY p.id DESC LIMIT 1), 0) END AS unit_cost
         FROM rst_ingredients i
         LEFT JOIN rst_stock_moves m ON m.id = (SELECT MAX(id) FROM rst_stock_moves WHERE ingredient_id = i.id)
         ORDER BY i.code"
    ))
    .fetch_all(&ctx.pool)
    .await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewIngredient {
    #[serde(alias = "sku")]
    pub code: String,
    pub name: String,
    #[serde(default = "kg")]
    pub unit: String,
}

fn kg() -> String {
    "公斤".into()
}

pub async fn create_ingredient(ctx: &ModuleContext, i: &NewIngredient) -> ModuleResult<i64> {
    if i.code.trim().is_empty() || i.name.trim().is_empty() {
        return Err(ModuleError::invalid("食材代碼與名稱必填"));
    }
    let unit = if i.unit.trim().is_empty() { "公斤" } else { i.unit.trim() };
    Ok(sqlx::query_scalar("INSERT INTO rst_ingredients (code, name, unit) VALUES (?, ?, ?) RETURNING id")
        .bind(i.code.trim())
        .bind(i.name.trim())
        .bind(unit)
        .fetch_one(&ctx.pool)
        .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MenuItem {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub category: String,
    /// 含稅售價
    pub price: i64,
    pub is_active: bool,
}

pub async fn menu(ctx: &ModuleContext) -> ModuleResult<Vec<MenuItem>> {
    Ok(sqlx::query_as("SELECT id, code, name, category, price, is_active FROM rst_menu_items ORDER BY category, code").fetch_all(&ctx.pool).await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewMenuItem {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub price: i64,
}

pub async fn create_menu_item(ctx: &ModuleContext, m: &NewMenuItem) -> ModuleResult<i64> {
    if m.code.trim().is_empty() || m.name.trim().is_empty() {
        return Err(ModuleError::invalid("品項代碼與名稱必填"));
    }
    Ok(sqlx::query_scalar("INSERT INTO rst_menu_items (code, name, category, price) VALUES (?, ?, ?, ?) RETURNING id")
        .bind(m.code.trim())
        .bind(m.name.trim())
        .bind(m.category.trim())
        .bind(m.price)
        .fetch_one(&ctx.pool)
        .await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct MenuUpdate {
    pub code: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub price: Option<i64>,
    pub is_active: Option<bool>,
}

/// 菜單可以調價或停售；已日結的營收不受影響。
pub async fn update_menu_item(ctx: &ModuleContext, u: &MenuUpdate) -> ModuleResult<()> {
    let r = sqlx::query(
        "UPDATE rst_menu_items SET name = COALESCE(?, name), category = COALESCE(?, category), price = COALESCE(?, price), is_active = COALESCE(?, is_active) WHERE code = ?",
    )
    .bind(&u.name)
    .bind(&u.category)
    .bind(u.price)
    .bind(u.is_active)
    .bind(&u.code)
    .execute(&ctx.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(ModuleError::not_found(format!("找不到品項 {}", u.code)));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct RecipeLine {
    pub ingredient: String,
    #[serde(default)]
    #[sqlx(default)]
    pub ingredient_name: String,
    #[serde(default)]
    #[sqlx(default)]
    pub unit: String,
    /// 每份用量（顯示單位，例如 0.15 公斤）
    pub qty: f64,
}

pub async fn recipe(ctx: &ModuleContext, item: &str) -> ModuleResult<Vec<RecipeLine>> {
    Ok(sqlx::query_as(&format!(
        "SELECT i.code AS ingredient, i.name AS ingredient_name, i.unit, r.qty / {QTY_SCALE}.0 AS qty
         FROM rst_recipes r JOIN rst_ingredients i ON i.id = r.ingredient_id JOIN rst_menu_items m ON m.id = r.menu_item_id
         WHERE m.code = ? ORDER BY i.code"
    ))
    .bind(item)
    .fetch_all(&ctx.pool)
    .await?)
}

/// 整份覆蓋一個品項的食譜。
pub async fn set_recipe(ctx: &ModuleContext, item: &str, lines: &[RecipeLine]) -> ModuleResult<()> {
    let mut tx = ctx.pool.begin().await?;
    let mid: i64 = sqlx::query_scalar("SELECT id FROM rst_menu_items WHERE code = ?")
        .bind(item)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到品項 {item}")))?;
    sqlx::query("DELETE FROM rst_recipes WHERE menu_item_id = ?").bind(mid).execute(&mut *tx).await?;
    let mut seen = BTreeSet::new();
    for l in lines {
        let q = crate::stock::qty_from(l.qty);
        if q <= 0 {
            return Err(ModuleError::invalid(format!("{} 用量必須大於零", l.ingredient)));
        }
        if !seen.insert(l.ingredient.clone()) {
            return Err(ModuleError::invalid(format!("食材 {} 重複", l.ingredient)));
        }
        let iid = crate::stock::ingredient_id(&mut tx, &l.ingredient).await?;
        sqlx::query("INSERT INTO rst_recipes (menu_item_id, ingredient_id, qty) VALUES (?, ?, ?)").bind(mid).bind(iid).bind(q).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PaymentMethod {
    pub code: String,
    pub name: String,
    pub account_role: String,
}

pub async fn payment_methods(ctx: &ModuleContext) -> ModuleResult<Vec<PaymentMethod>> {
    Ok(sqlx::query_as("SELECT code, name, account_role FROM rst_payment_methods ORDER BY sort").fetch_all(&ctx.pool).await?)
}

#[derive(Debug, Clone, Serialize)]
pub struct MenuCost {
    pub code: String,
    pub name: String,
    pub category: String,
    pub price: i64,
    /// 未稅售價（一般營業人）
    pub net_price: i64,
    /// 依食譜與目前平均成本計算的理論食材成本
    pub cost: i64,
    /// 食材成本率（萬分比）
    pub cost_rate_bp: i64,
    pub has_recipe: bool,
}

/// 每個品項的理論食材成本與成本率。
pub async fn menu_costs(ctx: &ModuleContext) -> ModuleResult<Vec<MenuCost>> {
    let small = erp_core::settings::get(&ctx.pool, "vat_mode").await?.as_deref() == Some("small");
    let unit: std::collections::HashMap<String, i64> = ingredients(ctx).await?.into_iter().map(|i| (i.sku, i.unit_cost)).collect();
    let mut out = Vec::new();
    for m in menu(ctx).await? {
        let r = recipe(ctx, &m.code).await?;
        let cost: f64 = r.iter().map(|l| l.qty * *unit.get(&l.ingredient).unwrap_or(&0) as f64).sum();
        let cost = cost.round() as i64;
        let net_price = if small { m.price } else { split_inclusive(m.price).0 };
        out.push(MenuCost {
            cost_rate_bp: if net_price > 0 { cost * 10_000 / net_price } else { 0 },
            has_recipe: !r.is_empty(),
            code: m.code,
            name: m.name,
            category: m.category,
            price: m.price,
            net_price,
            cost,
        });
    }
    Ok(out)
}

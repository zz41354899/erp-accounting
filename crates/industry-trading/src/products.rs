use erp_module_api::{ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Product {
    pub id: i64,
    pub sku: String,
    pub name: String,
    pub unit: String,
    pub sale_price: i64,
    pub is_active: bool,
    /// 目前庫存數量與成本（移動平均）
    pub stock_qty: i64,
    pub stock_cost: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewProduct {
    pub sku: String,
    pub name: String,
    #[serde(default = "default_unit")]
    pub unit: String,
    #[serde(default)]
    pub sale_price: i64,
}

fn default_unit() -> String {
    "個".into()
}

pub async fn list(ctx: &ModuleContext) -> ModuleResult<Vec<Product>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.sku, p.name, p.unit, p.sale_price, p.is_active,
                COALESCE((SELECT balance_qty FROM trd_stock_moves m WHERE m.product_id = p.id ORDER BY m.id DESC LIMIT 1), 0) AS stock_qty,
                COALESCE((SELECT balance_cost FROM trd_stock_moves m WHERE m.product_id = p.id ORDER BY m.id DESC LIMIT 1), 0) AS stock_cost
         FROM trd_products p ORDER BY p.sku",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

pub async fn create(ctx: &ModuleContext, p: &NewProduct) -> ModuleResult<i64> {
    if p.sku.trim().is_empty() || p.name.trim().is_empty() {
        return Err(ModuleError::invalid("商品編號與名稱必填"));
    }
    Ok(sqlx::query_scalar("INSERT INTO trd_products (sku, name, unit, sale_price) VALUES (?, ?, ?, ?) RETURNING id")
        .bind(p.sku.trim())
        .bind(p.name.trim())
        .bind(p.unit.trim())
        .bind(p.sale_price)
        .fetch_one(&ctx.pool)
        .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct StockMove {
    pub id: i64,
    pub move_date: String,
    pub doc_no: String,
    pub kind: String,
    pub qty: i64,
    pub cost_amount: i64,
    pub balance_qty: i64,
    pub balance_cost: i64,
}

pub async fn moves(ctx: &ModuleContext, sku: &str) -> ModuleResult<Vec<StockMove>> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.move_date, d.doc_no, d.kind, m.qty, m.cost_amount, m.balance_qty, m.balance_cost
         FROM trd_stock_moves m JOIN trd_products p ON p.id = m.product_id JOIN trd_documents d ON d.id = m.document_id
         WHERE p.sku = ? ORDER BY m.id",
    )
    .bind(sku)
    .fetch_all(&ctx.pool)
    .await?)
}

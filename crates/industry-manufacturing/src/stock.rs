//! 料件庫存：移動加權平均，不允許負庫存。數量以千分之一為單位。

use erp_core::service::Tx;
use erp_module_api::{ModuleError, ModuleResult};

pub const QTY_SCALE: i64 = 1000;

pub fn qty_from(v: f64) -> i64 {
    (v * QTY_SCALE as f64).round() as i64
}

pub fn qty_show(q: i64) -> f64 {
    q as f64 / QTY_SCALE as f64
}

pub fn div_round(a: i128, b: i128) -> i64 {
    if b == 0 {
        return 0;
    }
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    (if a >= 0 { (a + b / 2) / b } else { -((-a + b / 2) / b) }) as i64
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub kind: String,
    pub unit: String,
}

pub async fn item(tx: &mut Tx<'_>, code: &str) -> ModuleResult<Item> {
    let r: Option<(i64, String, String, String, String)> = sqlx::query_as("SELECT id, code, name, kind, unit FROM mfg_items WHERE code = ?")
        .bind(code.trim())
        .fetch_optional(&mut **tx)
        .await?;
    let (id, code, name, kind, unit) = r.ok_or_else(|| ModuleError::not_found(format!("找不到料件 {code}")))?;
    Ok(Item { id, code, name, kind, unit })
}

pub async fn item_by_id(tx: &mut Tx<'_>, id: i64) -> ModuleResult<Item> {
    let (id, code, name, kind, unit): (i64, String, String, String, String) =
        sqlx::query_as("SELECT id, code, name, kind, unit FROM mfg_items WHERE id = ?").bind(id).fetch_one(&mut **tx).await?;
    Ok(Item { id, code, name, kind, unit })
}

/// 料件類別對應的存貨科目角色
pub fn inventory_role(kind: &str) -> &'static str {
    if kind == "finished" {
        "mfg_finished"
    } else {
        "mfg_material"
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Balance {
    pub qty: i64,
    pub cost: i64,
}

pub async fn balance(tx: &mut Tx<'_>, item_id: i64) -> ModuleResult<(Option<String>, Balance)> {
    let row: Option<(String, i64, i64)> =
        sqlx::query_as("SELECT move_date, balance_qty, balance_cost FROM mfg_stock_moves WHERE item_id = ? ORDER BY id DESC LIMIT 1")
            .bind(item_id)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(match row {
        Some((d, q, c)) => (Some(d), Balance { qty: q, cost: c }),
        None => (None, Balance::default()),
    })
}

/// 寫入一筆異動並回傳記入存貨的成本（出庫為負）。入庫給定成本；出庫依移動平均。
pub async fn apply(tx: &mut Tx<'_>, item: &Item, date: &str, kind: &str, ref_no: &str, qty: i64, given_cost: Option<i64>) -> ModuleResult<i64> {
    let (last_date, b) = balance(tx, item.id).await?;
    if let Some(ld) = &last_date {
        if date < ld.as_str() {
            return Err(ModuleError::invalid(format!("{} 最後異動日為 {ld}，不能補登更早日期的單據（移動平均成本會失準）", item.name)));
        }
    }
    let new_qty = b.qty + qty;
    if new_qty < 0 {
        return Err(ModuleError::invalid(format!(
            "{} 庫存不足：結存 {} {}，需要 {} {}",
            item.name,
            qty_show(b.qty),
            item.unit,
            qty_show(-qty),
            item.unit
        )));
    }
    let cost = match given_cost {
        Some(c) => c,
        None if new_qty == 0 => -b.cost,
        None if b.qty > 0 => div_round(b.cost as i128 * qty as i128, b.qty as i128),
        None => 0,
    };
    if b.cost + cost < 0 {
        return Err(ModuleError::invalid(format!("{} 存貨成本不能為負", item.name)));
    }
    sqlx::query(
        "INSERT INTO mfg_stock_moves (item_id, move_date, kind, ref_no, qty, cost_amount, balance_qty, balance_cost) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(item.id)
    .bind(date)
    .bind(kind)
    .bind(ref_no)
    .bind(qty)
    .bind(cost)
    .bind(new_qty)
    .bind(b.cost + cost)
    .execute(&mut **tx)
    .await?;
    Ok(cost)
}

pub fn vat_round(net: i64) -> i64 {
    let scale = erp_core::money::MINOR_UNIT_SCALE;
    div_round(net as i128 * 5, 100 * scale as i128) * scale
}

pub async fn setting_i64(tx: &mut Tx<'_>, key: &str) -> ModuleResult<i64> {
    let v: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?").bind(key).fetch_optional(&mut **tx).await?;
    Ok(v.and_then(|s| s.parse().ok()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounding() {
        assert_eq!(vat_round(10_000), 500);
        assert_eq!(vat_round(1_010), 100); // 10.10 元 × 5% = 0.505 → 1 元
        assert_eq!(div_round(-5, 2), -3);
    }
}

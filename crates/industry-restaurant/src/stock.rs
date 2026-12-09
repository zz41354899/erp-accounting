//! 食材庫存：移動加權平均。數量以千分之一為單位。

use erp_core::service::Tx;
use erp_module_api::{ModuleError, ModuleResult};

pub const QTY_SCALE: i64 = 1000;

pub fn qty_from(v: f64) -> i64 {
    (v * QTY_SCALE as f64).round() as i64
}

fn div_round(a: i128, b: i128) -> i64 {
    if b == 0 {
        return 0;
    }
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    (if a >= 0 { (a + b / 2) / b } else { -((-a + b / 2) / b) }) as i64
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Balance {
    pub qty: i64,
    pub cost: i64,
}

pub async fn balance(tx: &mut Tx<'_>, ingredient_id: i64) -> ModuleResult<(Option<String>, Balance)> {
    let row: Option<(String, i64, i64)> =
        sqlx::query_as("SELECT move_date, balance_qty, balance_cost FROM rst_stock_moves WHERE ingredient_id = ? ORDER BY id DESC LIMIT 1")
            .bind(ingredient_id)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(match row {
        Some((d, q, c)) => (Some(d), Balance { qty: q, cost: c }),
        None => (None, Balance::default()),
    })
}

/// 結存為正時用平均成本，否則用最近一次進貨（或期初）的單位成本。回傳每一個最小單位的成本 ×QTY_SCALE 的分子分母。
async fn unit_cost(tx: &mut Tx<'_>, ingredient_id: i64, b: Balance) -> ModuleResult<(i64, i64)> {
    if b.qty > 0 {
        return Ok((b.cost, b.qty));
    }
    let last: Option<(i64, i64)> = sqlx::query_as(
        "SELECT cost_amount, qty FROM rst_stock_moves WHERE ingredient_id = ? AND kind IN ('purchase','opening') AND qty > 0 ORDER BY id DESC LIMIT 1",
    )
    .bind(ingredient_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(last.unwrap_or((0, 1)))
}

/// 寫入一筆異動。進貨與期初給定成本；扣料與盤點依移動平均計算成本。
/// 回傳（記入存貨的成本，差額）。差額只在進貨剛好補平負庫存時出現，由呼叫端記入食材成本。
pub async fn apply(
    tx: &mut Tx<'_>,
    ingredient_id: i64,
    date: &str,
    kind: &str,
    ref_no: &str,
    qty: i64,
    given_cost: Option<i64>,
) -> ModuleResult<(i64, i64)> {
    let (last_date, b) = balance(tx, ingredient_id).await?;
    if let Some(ld) = &last_date {
        if date < ld.as_str() {
            let name: String = sqlx::query_scalar("SELECT name FROM rst_ingredients WHERE id = ?").bind(ingredient_id).fetch_one(&mut **tx).await?;
            return Err(ModuleError::invalid(format!("{name} 最後異動日為 {ld}，不能補登更早日期的單據（移動平均成本會失準）")));
        }
    }
    let cost = match given_cost {
        Some(c) => c,
        None => {
            let new_qty = b.qty + qty;
            if new_qty == 0 {
                -b.cost
            } else {
                let (num, den) = unit_cost(tx, ingredient_id, b).await?;
                div_round(num as i128 * qty as i128, den as i128)
            }
        }
    };
    let (bq, bc) = (b.qty + qty, if b.qty + qty == 0 { 0 } else { b.cost + cost });
    let moved = bc - b.cost;
    let variance = cost - moved;
    sqlx::query(
        "INSERT INTO rst_stock_moves (ingredient_id, move_date, kind, ref_no, qty, cost_amount, balance_qty, balance_cost) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(ingredient_id)
    .bind(date)
    .bind(kind)
    .bind(ref_no)
    .bind(qty)
    .bind(moved)
    .bind(bq)
    .bind(bc)
    .execute(&mut **tx)
    .await?;
    Ok((moved, variance))
}

pub async fn ingredient_id(tx: &mut Tx<'_>, code: &str) -> ModuleResult<i64> {
    sqlx::query_scalar("SELECT id FROM rst_ingredients WHERE code = ?")
        .bind(code.trim())
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到食材 {code}")))
}

pub fn vat_round(net: i64) -> i64 {
    let scale = erp_core::money::MINOR_UNIT_SCALE;
    (net * 5 + 50 * scale) / (100 * scale) * scale
}

/// 含稅金額拆出未稅（以元四捨五入）
pub fn split_inclusive(gross: i64) -> (i64, i64) {
    let scale = erp_core::money::MINOR_UNIT_SCALE;
    let net = div_round(gross as i128 * 100, 105 * scale as i128) * scale;
    (net, gross - net)
}

pub async fn vat_mode(tx: &mut Tx<'_>) -> ModuleResult<String> {
    let m: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'vat_mode'").fetch_optional(&mut **tx).await?;
    Ok(m.filter(|s| s == "small").unwrap_or_else(|| "general".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inclusive_split() {
        // 含稅 105 元 → 未稅 100、稅 5；含稅 100 元 → 未稅 95、稅 5
        assert_eq!(split_inclusive(10_500), (10_000, 500));
        assert_eq!(split_inclusive(10_000), (9_500, 500));
        assert_eq!(div_round(-5, 2), -3);
    }
}

//! 期初庫存：在開帳基準日把每個商品的數量與成本放進來。
//! 傳票為 借 商品存貨／貸 開帳過渡，不產生發票、不列入 401。

use std::collections::BTreeSet;

use erp_core::chart::role_code;
use erp_core::opening;
use erp_core::service::post_in_tx;
use erp_core::Money;
use erp_module_api::{JournalDraft, JournalLineDraft as L, ModuleContext, ModuleError, ModuleResult};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningStockLine {
    pub sku: String,
    pub qty: i64,
    /// 單位成本（系統金額單位）
    pub unit_cost: i64,
}

pub async fn create_stock(ctx: &ModuleContext, lines: &[OpeningStockLine]) -> ModuleResult<String> {
    if lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一個商品"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (cutoff, clearing) = opening::begin_detail(&mut tx).await?;
    let mut seen = BTreeSet::new();
    let mut prepared = Vec::new();
    for l in lines {
        let sku = l.sku.trim();
        if l.qty <= 0 || l.unit_cost < 0 {
            return Err(ModuleError::invalid(format!("{sku}：數量必須大於零，成本不能為負")));
        }
        if !seen.insert(sku.to_string()) {
            return Err(ModuleError::invalid(format!("商品 {sku} 重複")));
        }
        let pid: i64 = sqlx::query_scalar("SELECT id FROM trd_products WHERE sku = ?")
            .bind(sku)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ModuleError::not_found(format!("找不到商品 {sku}")))?;
        let moved: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM trd_stock_moves WHERE product_id = ?").bind(pid).fetch_one(&mut *tx).await?;
        if moved > 0 {
            return Err(ModuleError::invalid(format!("商品 {sku} 已經有庫存異動，不能再輸入期初庫存")));
        }
        prepared.push((pid, l.qty, l.unit_cost, l.qty * l.unit_cost));
    }
    let net: i64 = prepared.iter().map(|p| p.3).sum();
    if net <= 0 {
        return Err(ModuleError::invalid("期初庫存總成本必須大於零"));
    }
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM trd_documents WHERE is_opening = 1").fetch_one(&mut *tx).await?;
    let doc_no = format!("OP-{}-{seq:04}", cutoff.format("%Y%m"));
    let inventory = role_code(&mut *tx, "inventory").await?;
    let entry = post_in_tx(
        &mut tx,
        &JournalDraft::new(
            cutoff,
            format!("期初庫存 {doc_no}"),
            "opening:stock",
            vec![L::debit(&inventory, Money(net)).memo(doc_no.clone()), L::credit(&clearing, Money(net)).memo(doc_no.clone())],
        ),
    )
    .await?;
    let doc_id: i64 = sqlx::query_scalar(
        "INSERT INTO trd_documents (doc_no, kind, doc_date, payment, invoice_format, tax_type, net, tax, total, cost_total, entry_id, memo, is_opening)
         VALUES (?, 'purchase', ?, 'cash', '22', '3', ?, 0, ?, ?, ?, '期初庫存', 1) RETURNING id",
    )
    .bind(&doc_no)
    .bind(cutoff.to_string())
    .bind(net)
    .bind(net)
    .bind(net)
    .bind(entry.id)
    .fetch_one(&mut *tx)
    .await?;
    for (i, (pid, qty, cost, amount)) in prepared.iter().enumerate() {
        sqlx::query(
            "INSERT INTO trd_document_lines (document_id, line_no, product_id, qty, unit_price, amount, cost_amount) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(doc_id)
        .bind(i as i64 + 1)
        .bind(pid)
        .bind(qty)
        .bind(cost)
        .bind(amount)
        .bind(amount)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO trd_stock_moves (product_id, document_id, move_date, qty, cost_amount, balance_qty, balance_cost) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(pid)
        .bind(doc_id)
        .bind(cutoff.to_string())
        .bind(qty)
        .bind(amount)
        .bind(qty)
        .bind(amount)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(doc_no)
}

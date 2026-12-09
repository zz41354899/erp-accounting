//! 食材進貨、日結營收、盤點、撥款、期初食材。

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use erp_core::arap::{self, DocKind, NewDocument};
use erp_core::chart::role_code;
use erp_core::service::{post_in_tx, Tx};
use erp_core::{opening, Money};
use erp_module_api::{JournalDraft, JournalLineDraft as L, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::stock::{self, qty_from, split_inclusive, vat_mode, vat_round};

async fn next_no(tx: &mut Tx<'_>, table: &str, date_col: &str, prefix: &str, date: NaiveDate) -> ModuleResult<String> {
    let seq: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) + 1 FROM {table} WHERE substr({date_col}, 1, 7) = ?"))
        .bind(date.format("%Y-%m").to_string())
        .fetch_one(&mut **tx)
        .await?;
    Ok(format!("{prefix}-{}-{seq:04}", date.format("%Y%m")))
}

fn push(lines: &mut Vec<L>, code: &str, amount: i64, memo: &str) {
    if amount > 0 {
        lines.push(L::debit(code, Money(amount)).memo(memo.to_string()));
    } else if amount < 0 {
        lines.push(L::credit(code, Money(-amount)).memo(memo.to_string()));
    }
}

// ---------------------------------------------------------------- 進貨

#[derive(Debug, Clone, Deserialize)]
pub struct PurchaseLine {
    pub ingredient: String,
    /// 數量（顯示單位，可有小數）
    pub qty: f64,
    /// 這一行的未稅金額
    pub amount: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewPurchase {
    pub date: NaiveDate,
    /// 廠商代碼；市場現金採購可以不填
    pub counterparty_code: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    /// 未填時：有發票號碼的一般營業人以 5% 計算，否則為 0
    pub tax: Option<i64>,
    pub cash_account_code: Option<String>,
    pub credit_days: Option<u64>,
    #[serde(default)]
    pub memo: String,
    pub lines: Vec<PurchaseLine>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Purchase {
    pub id: i64,
    pub doc_no: String,
    pub doc_date: String,
    pub counterparty_name: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    pub net: i64,
    pub tax: i64,
    pub deductible: bool,
    pub total: i64,
    pub memo: String,
}

pub async fn purchases(ctx: &ModuleContext) -> ModuleResult<Vec<Purchase>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.doc_no, p.doc_date, c.name AS counterparty_name, p.payment, p.invoice_no, p.net, p.tax, p.deductible, p.total, p.memo
         FROM rst_purchases p LEFT JOIN counterparties c ON c.id = p.counterparty_id ORDER BY p.doc_date DESC, p.id DESC LIMIT 300",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

pub async fn create_purchase(ctx: &ModuleContext, p: &NewPurchase) -> ModuleResult<String> {
    if p.lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項食材"));
    }
    if !matches!(p.payment.as_str(), "cash" | "credit") {
        return Err(ModuleError::invalid("付款方式必須是 cash 或 credit"));
    }
    let vendor = p.counterparty_code.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if p.payment == "credit" && vendor.is_none() {
        return Err(ModuleError::invalid("賒帳必須指定廠商"));
    }
    let invoice_no = p.invoice_no.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty());
    let mut tx = ctx.pool.begin().await?;
    let mode = vat_mode(&mut tx).await?;
    let net: i64 = p.lines.iter().map(|l| l.amount).sum();
    if net <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let tax = p.tax.unwrap_or(if invoice_no.is_some() && mode == "general" { vat_round(net) } else { 0 });
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    // 小規模營業人或沒有發票：稅額不能扣抵，併入食材成本
    let deductible = mode == "general" && invoice_no.is_some() && tax > 0;
    let cost_base = if deductible { net } else { net + tax };
    let cp_id: Option<i64> = match vendor {
        Some(code) => Some(
            sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ?")
                .bind(code)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ModuleError::not_found(format!("找不到廠商 {code}")))?,
        ),
        None => None,
    };
    let doc_no = next_no(&mut tx, "rst_purchases", "doc_date", "RP", p.date).await?;
    let date = p.date.to_string();

    // 庫存：依金額比例分攤不可扣抵的稅額
    let mut moved_total = 0;
    let mut variance_total = 0;
    let mut allocated = 0;
    let mut prepared = Vec::new();
    for (i, l) in p.lines.iter().enumerate() {
        let q = qty_from(l.qty);
        if q <= 0 || l.amount < 0 {
            return Err(ModuleError::invalid(format!("{}：數量必須大於零，金額不能為負", l.ingredient)));
        }
        let iid = stock::ingredient_id(&mut tx, &l.ingredient).await?;
        let cost = if i + 1 == p.lines.len() { cost_base - allocated } else { (cost_base as i128 * l.amount as i128 / net as i128) as i64 };
        allocated += cost;
        let (moved, variance) = stock::apply(&mut tx, iid, &date, "purchase", &doc_no, q, Some(cost)).await?;
        moved_total += moved;
        variance_total += variance;
        prepared.push((iid, q, l.amount));
    }

    let inv = role_code(&mut *tx, "ingredient_inventory").await?;
    let food_cost = role_code(&mut *tx, "food_cost").await?;
    let input_tax = role_code(&mut *tx, "input_tax").await?;
    let mut arap_no = None;
    let entry_id = if p.payment == "credit" {
        // 應付帳款傳票：借 食材存貨（含不可扣抵稅額）、進項稅額；貸 應付帳款
        let no = arap::create_document_in_tx(
            &mut tx,
            &NewDocument {
                kind: DocKind::Payable,
                counterparty_code: vendor.unwrap().to_string(),
                doc_date: p.date,
                due_date: p.date.checked_add_days(Days::new(p.credit_days.unwrap_or(30))).unwrap(),
                description: format!("食材進貨 {doc_no}"),
                invoice_no: invoice_no.clone(),
                net: Money(cost_base),
                tax: Money(if deductible { tax } else { 0 }),
                offset_account_code: inv.clone(),
                source: "restaurant:purchase".into(),
            },
        )
        .await?;
        let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut *tx).await?;
        if variance_total != 0 {
            // 補平負庫存時的成本差額轉入食材成本
            let mut lines = Vec::new();
            push(&mut lines, &food_cost, variance_total, &doc_no);
            push(&mut lines, &inv, -variance_total, &doc_no);
            post_in_tx(&mut tx, &JournalDraft::new(p.date, format!("食材成本差額 {doc_no}"), "restaurant:purchase", lines)).await?;
        }
        arap_no = Some(no);
        id
    } else {
        let cash = match &p.cash_account_code {
            Some(c) if !c.is_empty() => c.clone(),
            _ => role_code(&mut *tx, "cash").await?,
        };
        let mut lines = Vec::new();
        push(&mut lines, &inv, moved_total, &doc_no);
        push(&mut lines, &food_cost, variance_total, &doc_no);
        if deductible {
            push(&mut lines, &input_tax, tax, &doc_no);
        }
        push(&mut lines, &cash, -(net + tax), &doc_no);
        post_in_tx(&mut tx, &JournalDraft::new(p.date, format!("食材進貨 {doc_no}"), "restaurant:purchase", lines)).await?.id
    };

    let pid: i64 = sqlx::query_scalar(
        "INSERT INTO rst_purchases (doc_no, doc_date, counterparty_id, payment, invoice_no, net, tax, deductible, total, entry_id, arap_doc_no, memo)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&doc_no)
    .bind(&date)
    .bind(cp_id)
    .bind(&p.payment)
    .bind(&invoice_no)
    .bind(net)
    .bind(tax)
    .bind(deductible)
    .bind(net + tax)
    .bind(entry_id)
    .bind(&arap_no)
    .bind(p.memo.trim())
    .fetch_one(&mut *tx)
    .await?;
    for (i, (iid, q, amount)) in prepared.iter().enumerate() {
        sqlx::query("INSERT INTO rst_purchase_lines (purchase_id, line_no, ingredient_id, qty, amount) VALUES (?, ?, ?, ?, ?)")
            .bind(pid)
            .bind(i as i64 + 1)
            .bind(iid)
            .bind(q)
            .bind(amount)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(doc_no)
}

// ---------------------------------------------------------------- 日結

#[derive(Debug, Clone, Deserialize)]
pub struct SaleItem {
    pub code: String,
    pub qty: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SalePayment {
    pub method: String,
    pub amount: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewDailySale {
    pub date: NaiveDate,
    pub items: Vec<SaleItem>,
    pub payments: Vec<SalePayment>,
    pub invoice_from: Option<String>,
    pub invoice_to: Option<String>,
    #[serde(default)]
    pub invoice_count: i64,
    #[serde(default)]
    pub memo: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DailySale {
    pub id: i64,
    pub doc_no: String,
    pub sale_date: String,
    pub gross: i64,
    pub net: i64,
    pub tax: i64,
    pub cost_total: i64,
    pub invoice_from: Option<String>,
    pub invoice_to: Option<String>,
    pub invoice_count: i64,
    pub memo: String,
}

pub async fn daily_sales(ctx: &ModuleContext) -> ModuleResult<Vec<DailySale>> {
    Ok(sqlx::query_as(
        "SELECT id, doc_no, sale_date, gross, net, tax, cost_total, invoice_from, invoice_to, invoice_count, memo
         FROM rst_daily_sales ORDER BY sale_date DESC, id DESC LIMIT 400",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 日結：記營收（含稅售價拆稅、依付款方式借記現金或應收款），並依食譜扣食材、結轉食材成本。
pub async fn close_day(ctx: &ModuleContext, s: &NewDailySale) -> ModuleResult<String> {
    if s.items.is_empty() {
        return Err(ModuleError::invalid("至少需要一個品項"));
    }
    let mut tx = ctx.pool.begin().await?;
    let mode = vat_mode(&mut tx).await?;
    let date = s.date.to_string();

    // 品項
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    for it in &s.items {
        if it.qty <= 0 {
            return Err(ModuleError::invalid(format!("{} 數量必須大於零", it.code)));
        }
        if !seen.insert(it.code.clone()) {
            return Err(ModuleError::invalid(format!("品項 {} 重複", it.code)));
        }
        let (id, price): (i64, i64) = sqlx::query_as("SELECT id, price FROM rst_menu_items WHERE code = ?")
            .bind(&it.code)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ModuleError::not_found(format!("找不到品項 {}", it.code)))?;
        items.push((id, it.qty, price * it.qty));
    }
    let gross: i64 = items.iter().map(|i| i.2).sum();
    if gross <= 0 {
        return Err(ModuleError::invalid("營收必須大於零"));
    }
    let paid: i64 = s.payments.iter().map(|p| p.amount).sum();
    if paid != gross {
        return Err(ModuleError::invalid(format!("收款合計 {} 與品項營收 {} 不一致", Money(paid), Money(gross))));
    }
    let (net, tax) = if mode == "small" { (gross, 0) } else { split_inclusive(gross) };
    let doc_no = next_no(&mut tx, "rst_daily_sales", "sale_date", "DS", s.date).await?;

    // 營收傳票
    let revenue = role_code(&mut *tx, "food_revenue").await?;
    let output_tax = role_code(&mut *tx, "output_tax").await?;
    let mut lines = Vec::new();
    let mut pays = BTreeMap::new();
    for p in &s.payments {
        if p.amount <= 0 {
            return Err(ModuleError::invalid("收款金額必須大於零"));
        }
        let role: String = sqlx::query_scalar("SELECT account_role FROM rst_payment_methods WHERE code = ?")
            .bind(&p.method)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ModuleError::not_found(format!("找不到付款方式 {}", p.method)))?;
        let acct = role_code(&mut *tx, &role).await?;
        *pays.entry(p.method.clone()).or_insert(0) += p.amount;
        push(&mut lines, &acct, p.amount, &doc_no);
    }
    push(&mut lines, &revenue, -net, &doc_no);
    push(&mut lines, &output_tax, -tax, &doc_no);
    let entry = post_in_tx(&mut tx, &JournalDraft::new(s.date, format!("日結營收 {date}"), "restaurant:daily", lines)).await?;

    // 依食譜扣料
    let mut need: BTreeMap<i64, i64> = BTreeMap::new();
    let mut per_item: Vec<Vec<(i64, i64)>> = Vec::new();
    for (mid, qty, _) in &items {
        let rec: Vec<(i64, i64)> = sqlx::query_as("SELECT ingredient_id, qty FROM rst_recipes WHERE menu_item_id = ?").bind(mid).fetch_all(&mut *tx).await?;
        let use_: Vec<(i64, i64)> = rec.iter().map(|(iid, q)| (*iid, q * qty)).collect();
        for (iid, q) in &use_ {
            *need.entry(*iid).or_default() += q;
        }
        per_item.push(use_);
    }
    let mut ing_cost: BTreeMap<i64, (i64, i64)> = BTreeMap::new(); // 食材 → (用量, 成本)
    for (iid, q) in &need {
        let (moved, _) = stock::apply(&mut tx, *iid, &date, "consume", &doc_no, -q, None).await?;
        ing_cost.insert(*iid, (*q, -moved));
    }
    let cost_total: i64 = ing_cost.values().map(|v| v.1).sum();
    let cost_entry_id = if cost_total != 0 {
        let inv = role_code(&mut *tx, "ingredient_inventory").await?;
        let food_cost = role_code(&mut *tx, "food_cost").await?;
        let mut lines = Vec::new();
        push(&mut lines, &food_cost, cost_total, &doc_no);
        push(&mut lines, &inv, -cost_total, &doc_no);
        Some(post_in_tx(&mut tx, &JournalDraft::new(s.date, format!("結轉食材成本 {date}"), "restaurant:daily", lines)).await?.id)
    } else {
        None
    };

    let sid: i64 = sqlx::query_scalar(
        "INSERT INTO rst_daily_sales (doc_no, sale_date, gross, net, tax, cost_total, invoice_from, invoice_to, invoice_count, entry_id, cost_entry_id, memo)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&doc_no)
    .bind(&date)
    .bind(gross)
    .bind(net)
    .bind(tax)
    .bind(cost_total)
    .bind(s.invoice_from.as_deref().filter(|x| !x.is_empty()))
    .bind(s.invoice_to.as_deref().filter(|x| !x.is_empty()))
    .bind(s.invoice_count)
    .bind(entry.id)
    .bind(cost_entry_id)
    .bind(s.memo.trim())
    .fetch_one(&mut *tx)
    .await?;
    // 品項成本：依各食材實際扣料成本按用量分攤
    for ((mid, qty, amount), use_) in items.iter().zip(per_item.iter()) {
        let c: i64 = use_
            .iter()
            .map(|(iid, q)| {
                let (total_q, total_c) = ing_cost[iid];
                if total_q == 0 { 0 } else { (total_c as i128 * *q as i128 / total_q as i128) as i64 }
            })
            .sum();
        sqlx::query("INSERT INTO rst_daily_sale_items (sale_id, menu_item_id, qty, amount, cost) VALUES (?, ?, ?, ?, ?)")
            .bind(sid)
            .bind(mid)
            .bind(qty)
            .bind(amount)
            .bind(c)
            .execute(&mut *tx)
            .await?;
    }
    for (m, a) in pays {
        sqlx::query("INSERT INTO rst_daily_sale_payments (sale_id, method_code, amount) VALUES (?, ?, ?)").bind(sid).bind(m).bind(a).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(doc_no)
}

// ---------------------------------------------------------------- 盤點

#[derive(Debug, Clone, Deserialize)]
pub struct CountLine {
    pub ingredient: String,
    /// 實際盤點數量（顯示單位）
    pub qty: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewCount {
    pub date: NaiveDate,
    pub lines: Vec<CountLine>,
}

/// 盤點：把帳上數量調整成實際數量，差額記存貨盤損（盈）。
pub async fn count(ctx: &ModuleContext, c: &NewCount) -> ModuleResult<(String, i64)> {
    if c.lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項食材"));
    }
    let mut tx = ctx.pool.begin().await?;
    let doc_no = next_no(&mut tx, "rst_counts", "count_date", "IC", c.date).await?;
    let date = c.date.to_string();
    let mut variance = 0; // 存貨增加為正
    let mut seen = BTreeSet::new();
    for l in &c.lines {
        if l.qty < 0.0 {
            return Err(ModuleError::invalid(format!("{} 盤點數量不能為負", l.ingredient)));
        }
        if !seen.insert(l.ingredient.clone()) {
            return Err(ModuleError::invalid(format!("食材 {} 重複", l.ingredient)));
        }
        let iid = stock::ingredient_id(&mut tx, &l.ingredient).await?;
        let (_, b) = stock::balance(&mut tx, iid).await?;
        let diff = qty_from(l.qty) - b.qty;
        if diff == 0 && !(qty_from(l.qty) == 0 && b.cost != 0) {
            continue;
        }
        let (moved, _) = stock::apply(&mut tx, iid, &date, "count", &doc_no, diff, None).await?;
        variance += moved;
    }
    let entry_id = if variance != 0 {
        let inv = role_code(&mut *tx, "ingredient_inventory").await?;
        let var_acct = role_code(&mut *tx, "inventory_variance").await?;
        let mut lines = Vec::new();
        push(&mut lines, &inv, variance, &doc_no);
        push(&mut lines, &var_acct, -variance, &doc_no);
        Some(post_in_tx(&mut tx, &JournalDraft::new(c.date, format!("食材盤點 {doc_no}"), "restaurant:count", lines)).await?.id)
    } else {
        None
    };
    sqlx::query("INSERT INTO rst_counts (doc_no, count_date, variance, entry_id) VALUES (?, ?, ?, ?)")
        .bind(&doc_no)
        .bind(&date)
        .bind(variance)
        .bind(entry_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((doc_no, variance))
}

// ---------------------------------------------------------------- 撥款

#[derive(Debug, Clone, Deserialize)]
pub struct NewSettlement {
    pub date: NaiveDate,
    pub method: String,
    /// 這次撥款沖銷的營收金額（手續費前）
    pub gross: i64,
    #[serde(default)]
    pub fee: i64,
    pub bank_account_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Settlement {
    pub id: i64,
    pub settle_date: String,
    pub method: String,
    pub method_name: String,
    pub gross: i64,
    pub fee: i64,
}

pub async fn settlements(ctx: &ModuleContext) -> ModuleResult<Vec<Settlement>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.settle_date, s.method_code AS method, m.name AS method_name, s.gross, s.fee
         FROM rst_settlements s JOIN rst_payment_methods m ON m.code = s.method_code ORDER BY s.settle_date DESC, s.id DESC",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 刷卡、行動支付、外送平台撥款入帳：借 銀行存款、手續費；貸 應收款。
pub async fn settle(ctx: &ModuleContext, s: &NewSettlement) -> ModuleResult<i64> {
    if s.gross <= 0 || s.fee < 0 || s.fee > s.gross {
        return Err(ModuleError::invalid("撥款金額必須大於零，手續費不能超過撥款金額"));
    }
    let mut tx = ctx.pool.begin().await?;
    let role: String = sqlx::query_scalar("SELECT account_role FROM rst_payment_methods WHERE code = ?")
        .bind(&s.method)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到付款方式 {}", s.method)))?;
    if role == "cash" {
        return Err(ModuleError::invalid("現金不需要撥款"));
    }
    let receivable = role_code(&mut *tx, &role).await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(l.debit - l.credit), 0) FROM posted_lines l JOIN accounts a ON a.id = l.account_id WHERE a.code = ?",
    )
    .bind(&receivable)
    .fetch_one(&mut *tx)
    .await?;
    if s.gross > open {
        return Err(ModuleError::invalid(format!("撥款金額 {} 超過尚未撥款的餘額 {}", Money(s.gross), Money(open))));
    }
    let bank = match &s.bank_account_code {
        Some(b) if !b.is_empty() => b.clone(),
        _ => role_code(&mut *tx, "bank").await?,
    };
    let fee_acct = role_code(&mut *tx, "card_fee").await?;
    let mut lines = Vec::new();
    push(&mut lines, &bank, s.gross - s.fee, "撥款");
    push(&mut lines, &fee_acct, s.fee, "手續費");
    push(&mut lines, &receivable, -s.gross, "撥款");
    let name: String = sqlx::query_scalar("SELECT name FROM rst_payment_methods WHERE code = ?").bind(&s.method).fetch_one(&mut *tx).await?;
    let entry = post_in_tx(&mut tx, &JournalDraft::new(s.date, format!("{name}撥款"), "restaurant:settlement", lines)).await?;
    let id: i64 = sqlx::query_scalar("INSERT INTO rst_settlements (settle_date, method_code, gross, fee, entry_id) VALUES (?, ?, ?, ?, ?) RETURNING id")
        .bind(s.date.to_string())
        .bind(&s.method)
        .bind(s.gross)
        .bind(s.fee)
        .bind(entry.id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

// ---------------------------------------------------------------- 期初食材

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningLine {
    pub sku: String,
    pub qty: f64,
    /// 每單位成本
    pub unit_cost: i64,
}

pub async fn opening_stock(ctx: &ModuleContext, lines: &[OpeningLine]) -> ModuleResult<String> {
    if lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項食材"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (cutoff, clearing) = opening::begin_detail(&mut tx).await?;
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT ref_no) + 1 FROM rst_stock_moves WHERE kind = 'opening'").fetch_one(&mut *tx).await?;
    let doc_no = format!("OP-{}-{seq:04}", cutoff.format("%Y%m"));
    let mut total = 0;
    let mut seen = BTreeSet::new();
    for l in lines {
        let q = qty_from(l.qty);
        if q <= 0 || l.unit_cost < 0 {
            return Err(ModuleError::invalid(format!("{}：數量必須大於零，成本不能為負", l.sku)));
        }
        if !seen.insert(l.sku.trim().to_string()) {
            return Err(ModuleError::invalid(format!("食材 {} 重複", l.sku)));
        }
        let iid = stock::ingredient_id(&mut tx, &l.sku).await?;
        let moved: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rst_stock_moves WHERE ingredient_id = ?").bind(iid).fetch_one(&mut *tx).await?;
        if moved > 0 {
            return Err(ModuleError::invalid(format!("食材 {} 已經有庫存異動，不能再輸入期初", l.sku)));
        }
        let cost = (l.qty * l.unit_cost as f64).round() as i64;
        stock::apply(&mut tx, iid, &cutoff.to_string(), "opening", &doc_no, q, Some(cost)).await?;
        total += cost;
    }
    if total <= 0 {
        return Err(ModuleError::invalid("期初食材總成本必須大於零"));
    }
    let inv = role_code(&mut *tx, "ingredient_inventory").await?;
    post_in_tx(
        &mut tx,
        &JournalDraft::new(
            cutoff,
            format!("期初食材 {doc_no}"),
            "opening:stock",
            vec![L::debit(&inv, Money(total)).memo(doc_no.clone()), L::credit(&clearing, Money(total)).memo(doc_no.clone())],
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(doc_no)
}

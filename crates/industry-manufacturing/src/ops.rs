//! 原料進貨、銷貨、盤點、期初存貨。

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use erp_core::arap::{self, DocKind, NewDocument};
use erp_core::chart::role_code;
use erp_core::service::{post_in_tx, Tx};
use erp_core::{opening, Money};
use erp_module_api::{JournalDraft, JournalLineDraft as L, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};

use crate::stock::{self, div_round, inventory_role, qty_from, vat_round, QTY_SCALE};

pub(crate) async fn next_no(tx: &mut Tx<'_>, table: &str, date_col: &str, prefix: &str, date: NaiveDate) -> ModuleResult<String> {
    let like = format!("{prefix}-{}-%", date.format("%Y%m"));
    let no_col = if table == "mfg_work_orders" { "wo_no" } else if table == "mfg_wo_costs" { "ref_no" } else { "doc_no" };
    let seq: i64 = sqlx::query_scalar(&format!("SELECT COUNT(DISTINCT {no_col}) + 1 FROM {table} WHERE substr({date_col}, 1, 7) = ? AND {no_col} LIKE ?"))
        .bind(date.format("%Y-%m").to_string())
        .bind(like)
        .fetch_one(&mut **tx)
        .await?;
    Ok(format!("{prefix}-{}-{seq:04}", date.format("%Y%m")))
}

pub(crate) fn push(lines: &mut Vec<L>, code: &str, amount: i64, memo: &str) {
    if amount > 0 {
        lines.push(L::debit(code, Money(amount)).memo(memo.to_string()));
    } else if amount < 0 {
        lines.push(L::credit(code, Money(-amount)).memo(memo.to_string()));
    }
}

async fn counterparty(tx: &mut Tx<'_>, code: Option<&str>, what: &str) -> ModuleResult<Option<i64>> {
    match code {
        Some(c) => Ok(Some(
            sqlx::query_scalar("SELECT id FROM counterparties WHERE code = ?")
                .bind(c)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(|| ModuleError::not_found(format!("找不到{what} {c}")))?,
        )),
        None => Ok(None),
    }
}

fn clean_invoice(s: &Option<String>) -> Option<String> {
    s.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------- 進貨

#[derive(Debug, Clone, Deserialize)]
pub struct PurchaseLine {
    #[serde(alias = "material")]
    pub item: String,
    pub qty: f64,
    /// 這一行的未稅金額
    pub amount: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewPurchase {
    pub date: NaiveDate,
    pub counterparty_code: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    /// 未填時：有發票號碼以 5% 計算，否則為 0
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
         FROM mfg_purchases p LEFT JOIN counterparties c ON c.id = p.counterparty_id ORDER BY p.doc_date DESC, p.id DESC LIMIT 300",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 原料進貨：借 原料、進項稅額（無發票則併入成本）；貸 現金或應付帳款。
pub async fn create_purchase(ctx: &ModuleContext, p: &NewPurchase) -> ModuleResult<String> {
    if p.lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項原料"));
    }
    if !matches!(p.payment.as_str(), "cash" | "credit") {
        return Err(ModuleError::invalid("付款方式必須是 cash 或 credit"));
    }
    let vendor = p.counterparty_code.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if p.payment == "credit" && vendor.is_none() {
        return Err(ModuleError::invalid("賒帳必須指定廠商"));
    }
    let invoice_no = clean_invoice(&p.invoice_no);
    let net: i64 = p.lines.iter().map(|l| l.amount).sum();
    if net <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let tax = p.tax.unwrap_or(if invoice_no.is_some() { vat_round(net) } else { 0 });
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    let deductible = invoice_no.is_some() && tax > 0;
    let cost_base = if deductible { net } else { net + tax };
    let mut tx = ctx.pool.begin().await?;
    let cp_id = counterparty(&mut tx, vendor, "廠商").await?;
    let doc_no = next_no(&mut tx, "mfg_purchases", "doc_date", "PO", p.date).await?;
    let date = p.date.to_string();

    // 依金額比例分攤不可扣抵稅額；依料件類別記入原料或製成品存貨
    let mut by_account: BTreeMap<String, i64> = BTreeMap::new();
    let mut allocated = 0;
    let mut prepared = Vec::new();
    for (i, l) in p.lines.iter().enumerate() {
        let q = qty_from(l.qty);
        if q <= 0 || l.amount < 0 {
            return Err(ModuleError::invalid(format!("{}：數量必須大於零，金額不能為負", l.item)));
        }
        let it = stock::item(&mut tx, &l.item).await?;
        let cost = if i + 1 == p.lines.len() { cost_base - allocated } else { (cost_base as i128 * l.amount as i128 / net as i128) as i64 };
        allocated += cost;
        stock::apply(&mut tx, &it, &date, "purchase", &doc_no, q, Some(cost)).await?;
        *by_account.entry(role_code(&mut *tx, inventory_role(&it.kind)).await?).or_default() += cost;
        prepared.push((it.id, q, l.amount));
    }
    let input_tax = role_code(&mut *tx, "input_tax").await?;
    let mut arap_no = None;
    let entry_id = if p.payment == "credit" && by_account.len() == 1 {
        let (inv, _) = by_account.iter().next().unwrap();
        let no = arap::create_document_in_tx(
            &mut tx,
            &NewDocument {
                kind: DocKind::Payable,
                counterparty_code: vendor.unwrap().to_string(),
                doc_date: p.date,
                due_date: p.date.checked_add_days(Days::new(p.credit_days.unwrap_or(30))).unwrap(),
                description: format!("原料進貨 {doc_no}"),
                invoice_no: invoice_no.clone(),
                net: Money(cost_base),
                tax: Money(if deductible { tax } else { 0 }),
                offset_account_code: inv.clone(),
                source: "manufacturing:purchase".into(),
            },
        )
        .await?;
        let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut *tx).await?;
        arap_no = Some(no);
        id
    } else if p.payment == "credit" {
        return Err(ModuleError::invalid("賒帳進貨請把原料與製成品分開開單"));
    } else {
        let cash = match &p.cash_account_code {
            Some(c) if !c.is_empty() => c.clone(),
            _ => role_code(&mut *tx, "cash").await?,
        };
        let mut lines = Vec::new();
        for (acct, amt) in &by_account {
            push(&mut lines, acct, *amt, &doc_no);
        }
        if deductible {
            push(&mut lines, &input_tax, tax, &doc_no);
        }
        push(&mut lines, &cash, -(net + tax), &doc_no);
        post_in_tx(&mut tx, &JournalDraft::new(p.date, format!("原料進貨 {doc_no}"), "manufacturing:purchase", lines)).await?.id
    };

    let pid: i64 = sqlx::query_scalar(
        "INSERT INTO mfg_purchases (doc_no, doc_date, counterparty_id, payment, invoice_no, net, tax, deductible, total, entry_id, arap_doc_no, memo)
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
        sqlx::query("INSERT INTO mfg_purchase_lines (purchase_id, line_no, item_id, qty, amount) VALUES (?, ?, ?, ?, ?)")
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

// ---------------------------------------------------------------- 銷貨

#[derive(Debug, Clone, Deserialize)]
pub struct SaleLine {
    #[serde(alias = "product")]
    pub item: String,
    pub qty: f64,
    /// 未稅單價；未填用料件售價
    pub unit_price: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewSale {
    pub date: NaiveDate,
    pub counterparty_code: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    pub tax: Option<i64>,
    pub cash_account_code: Option<String>,
    pub credit_days: Option<u64>,
    #[serde(default)]
    pub memo: String,
    pub lines: Vec<SaleLine>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Sale {
    pub id: i64,
    pub doc_no: String,
    pub doc_date: String,
    pub counterparty_name: Option<String>,
    pub payment: String,
    pub invoice_no: Option<String>,
    pub net: i64,
    pub tax: i64,
    pub total: i64,
    pub cost_total: i64,
    pub memo: String,
}

pub async fn sales(ctx: &ModuleContext) -> ModuleResult<Vec<Sale>> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.doc_no, s.doc_date, c.name AS counterparty_name, s.payment, s.invoice_no, s.net, s.tax, s.total, s.cost_total, s.memo
         FROM mfg_sales s LEFT JOIN counterparties c ON c.id = s.counterparty_id ORDER BY s.doc_date DESC, s.id DESC LIMIT 300",
    )
    .fetch_all(&ctx.pool)
    .await?)
}

/// 銷貨：借 現金或應收帳款；貸 銷貨收入、銷項稅額。另借 銷貨成本、貸 製成品（移動平均）。
pub async fn create_sale(ctx: &ModuleContext, s: &NewSale) -> ModuleResult<String> {
    if s.lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項產品"));
    }
    if !matches!(s.payment.as_str(), "cash" | "credit") {
        return Err(ModuleError::invalid("收款方式必須是 cash 或 credit"));
    }
    let customer = s.counterparty_code.as_deref().map(str::trim).filter(|x| !x.is_empty());
    if s.payment == "credit" && customer.is_none() {
        return Err(ModuleError::invalid("賒銷必須指定客戶"));
    }
    let invoice_no = clean_invoice(&s.invoice_no);
    let mut tx = ctx.pool.begin().await?;
    let cp_id = counterparty(&mut tx, customer, "客戶").await?;
    let doc_no = next_no(&mut tx, "mfg_sales", "doc_date", "SO", s.date).await?;
    let date = s.date.to_string();

    let mut net = 0;
    let mut cost_by_account: BTreeMap<String, i64> = BTreeMap::new();
    let mut prepared = Vec::new();
    let mut seen = BTreeSet::new();
    for l in &s.lines {
        let q = qty_from(l.qty);
        if q <= 0 {
            return Err(ModuleError::invalid(format!("{} 數量必須大於零", l.item)));
        }
        if !seen.insert(l.item.trim().to_string()) {
            return Err(ModuleError::invalid(format!("產品 {} 重複", l.item)));
        }
        let it = stock::item(&mut tx, &l.item).await?;
        let price = match l.unit_price {
            Some(p) => p,
            None => sqlx::query_scalar("SELECT sale_price FROM mfg_items WHERE id = ?").bind(it.id).fetch_one(&mut *tx).await?,
        };
        if price < 0 {
            return Err(ModuleError::invalid("單價不能為負"));
        }
        let amount = div_round(price as i128 * q as i128, QTY_SCALE as i128);
        let cost = -stock::apply(&mut tx, &it, &date, "sale", &doc_no, -q, None).await?;
        *cost_by_account.entry(role_code(&mut *tx, inventory_role(&it.kind)).await?).or_default() += cost;
        net += amount;
        prepared.push((it.id, q, price, amount, cost));
    }
    if net <= 0 {
        return Err(ModuleError::invalid("銷貨金額必須大於零"));
    }
    let tax = s.tax.unwrap_or_else(|| vat_round(net));
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    let revenue = role_code(&mut *tx, "sales_revenue").await?;
    let mut arap_no = None;
    let entry_id = if s.payment == "credit" {
        let no = arap::create_document_in_tx(
            &mut tx,
            &NewDocument {
                kind: DocKind::Receivable,
                counterparty_code: customer.unwrap().to_string(),
                doc_date: s.date,
                due_date: s.date.checked_add_days(Days::new(s.credit_days.unwrap_or(30))).unwrap(),
                description: format!("銷貨 {doc_no}"),
                invoice_no: invoice_no.clone(),
                net: Money(net),
                tax: Money(tax),
                offset_account_code: revenue.clone(),
                source: "manufacturing:sale".into(),
            },
        )
        .await?;
        let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut *tx).await?;
        arap_no = Some(no);
        id
    } else {
        let cash = match &s.cash_account_code {
            Some(c) if !c.is_empty() => c.clone(),
            _ => role_code(&mut *tx, "cash").await?,
        };
        let output_tax = role_code(&mut *tx, "output_tax").await?;
        let mut lines = Vec::new();
        push(&mut lines, &cash, net + tax, &doc_no);
        push(&mut lines, &revenue, -net, &doc_no);
        push(&mut lines, &output_tax, -tax, &doc_no);
        post_in_tx(&mut tx, &JournalDraft::new(s.date, format!("銷貨 {doc_no}"), "manufacturing:sale", lines)).await?.id
    };
    let cost_total: i64 = cost_by_account.values().sum();
    let cost_entry_id = if cost_total != 0 {
        let cogs = role_code(&mut *tx, "cogs").await?;
        let mut lines = Vec::new();
        push(&mut lines, &cogs, cost_total, &doc_no);
        for (acct, amt) in &cost_by_account {
            push(&mut lines, acct, -amt, &doc_no);
        }
        Some(post_in_tx(&mut tx, &JournalDraft::new(s.date, format!("結轉銷貨成本 {doc_no}"), "manufacturing:sale", lines)).await?.id)
    } else {
        None
    };
    let sid: i64 = sqlx::query_scalar(
        "INSERT INTO mfg_sales (doc_no, doc_date, counterparty_id, payment, invoice_no, net, tax, total, cost_total, entry_id, cost_entry_id, arap_doc_no, memo)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&doc_no)
    .bind(&date)
    .bind(cp_id)
    .bind(&s.payment)
    .bind(&invoice_no)
    .bind(net)
    .bind(tax)
    .bind(net + tax)
    .bind(cost_total)
    .bind(entry_id)
    .bind(cost_entry_id)
    .bind(&arap_no)
    .bind(s.memo.trim())
    .fetch_one(&mut *tx)
    .await?;
    for (i, (iid, q, price, amount, cost)) in prepared.iter().enumerate() {
        sqlx::query("INSERT INTO mfg_sale_lines (sale_id, line_no, item_id, qty, unit_price, amount, cost) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(sid)
            .bind(i as i64 + 1)
            .bind(iid)
            .bind(q)
            .bind(price)
            .bind(amount)
            .bind(cost)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(doc_no)
}

// ---------------------------------------------------------------- 盤點

#[derive(Debug, Clone, Deserialize)]
pub struct CountLine {
    #[serde(alias = "material")]
    pub item: String,
    pub qty: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewCount {
    pub date: NaiveDate,
    pub lines: Vec<CountLine>,
}

/// 盤點：帳上數量調整為實際數量，差額記存貨盤損（盈）。盤盈依平均成本（無結存時依最近入庫成本）計價。
pub async fn count(ctx: &ModuleContext, c: &NewCount) -> ModuleResult<(String, i64)> {
    if c.lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項料件"));
    }
    let mut tx = ctx.pool.begin().await?;
    let doc_no = next_no(&mut tx, "mfg_counts", "count_date", "IC", c.date).await?;
    let date = c.date.to_string();
    let mut by_account: BTreeMap<String, i64> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for l in &c.lines {
        if l.qty < 0.0 {
            return Err(ModuleError::invalid(format!("{} 盤點數量不能為負", l.item)));
        }
        if !seen.insert(l.item.trim().to_string()) {
            return Err(ModuleError::invalid(format!("料件 {} 重複", l.item)));
        }
        let it = stock::item(&mut tx, &l.item).await?;
        let (_, b) = stock::balance(&mut tx, it.id).await?;
        let diff = qty_from(l.qty) - b.qty;
        if diff == 0 {
            continue;
        }
        let given = if b.qty == 0 {
            let last: Option<(i64, i64)> = sqlx::query_as(
                "SELECT cost_amount, qty FROM mfg_stock_moves WHERE item_id = ? AND kind IN ('purchase','opening','complete') AND qty > 0 ORDER BY id DESC LIMIT 1",
            )
            .bind(it.id)
            .fetch_optional(&mut *tx)
            .await?;
            Some(last.map(|(c, q)| div_round(c as i128 * diff as i128, q as i128)).unwrap_or(0))
        } else {
            None
        };
        let moved = stock::apply(&mut tx, &it, &date, "count", &doc_no, diff, given).await?;
        *by_account.entry(role_code(&mut *tx, inventory_role(&it.kind)).await?).or_default() += moved;
    }
    let variance: i64 = by_account.values().sum();
    let entry_id = if by_account.values().any(|v| *v != 0) {
        let var_acct = role_code(&mut *tx, "inventory_variance").await?;
        let mut lines = Vec::new();
        for (acct, amt) in &by_account {
            push(&mut lines, acct, *amt, &doc_no);
        }
        push(&mut lines, &var_acct, -variance, &doc_no);
        Some(post_in_tx(&mut tx, &JournalDraft::new(c.date, format!("存貨盤點 {doc_no}"), "manufacturing:count", lines)).await?.id)
    } else {
        None
    };
    sqlx::query("INSERT INTO mfg_counts (doc_no, count_date, variance, entry_id) VALUES (?, ?, ?, ?)")
        .bind(&doc_no)
        .bind(&date)
        .bind(variance)
        .bind(entry_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((doc_no, variance))
}

// ---------------------------------------------------------------- 期初存貨

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningLine {
    pub sku: String,
    pub qty: f64,
    /// 每單位成本
    pub unit_cost: i64,
}

pub async fn opening_stock(ctx: &ModuleContext, lines: &[OpeningLine]) -> ModuleResult<String> {
    if lines.is_empty() {
        return Err(ModuleError::invalid("至少需要一項料件"));
    }
    let mut tx = ctx.pool.begin().await?;
    let (cutoff, clearing) = opening::begin_detail(&mut tx).await?;
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT ref_no) + 1 FROM mfg_stock_moves WHERE kind = 'opening'").fetch_one(&mut *tx).await?;
    let doc_no = format!("OP-{}-{seq:04}", cutoff.format("%Y%m"));
    let mut by_account: BTreeMap<String, i64> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for l in lines {
        let q = qty_from(l.qty);
        if q <= 0 || l.unit_cost < 0 {
            return Err(ModuleError::invalid(format!("{}：數量必須大於零，成本不能為負", l.sku)));
        }
        if !seen.insert(l.sku.trim().to_string()) {
            return Err(ModuleError::invalid(format!("料件 {} 重複", l.sku)));
        }
        let it = stock::item(&mut tx, &l.sku).await?;
        let moved: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mfg_stock_moves WHERE item_id = ?").bind(it.id).fetch_one(&mut *tx).await?;
        if moved > 0 {
            return Err(ModuleError::invalid(format!("料件 {} 已經有庫存異動，不能再輸入期初", l.sku)));
        }
        let cost = div_round(l.unit_cost as i128 * q as i128, QTY_SCALE as i128);
        stock::apply(&mut tx, &it, &cutoff.to_string(), "opening", &doc_no, q, Some(cost)).await?;
        *by_account.entry(role_code(&mut *tx, inventory_role(&it.kind)).await?).or_default() += cost;
    }
    let total: i64 = by_account.values().sum();
    if total <= 0 {
        return Err(ModuleError::invalid("期初存貨總成本必須大於零"));
    }
    let mut jl = Vec::new();
    for (acct, amt) in &by_account {
        push(&mut jl, acct, *amt, &doc_no);
    }
    jl.push(L::credit(&clearing, Money(total)).memo(doc_no.clone()));
    post_in_tx(&mut tx, &JournalDraft::new(cutoff, format!("期初存貨 {doc_no}"), "opening:stock", jl)).await?;
    tx.commit().await?;
    Ok(doc_no)
}

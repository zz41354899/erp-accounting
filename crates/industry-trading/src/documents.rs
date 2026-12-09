//! 進貨、銷貨、進貨退出、銷貨退回。每張單據在一筆交易內完成：
//! 庫存異動（移動加權平均）→ 傳票（賒帳時同時開應收應付單）→ 單據紀錄。

use chrono::{Days, NaiveDate};
use erp_core::arap::{self, DocKind, NewDocument};
use erp_core::chart::role_code;
use erp_core::service::{post_in_tx, Tx};
use erp_core::Money;
use erp_module_api::{JournalDraft, JournalLineDraft as L, ModuleContext, ModuleError, ModuleResult};
use serde::{Deserialize, Serialize};
use sqlx::Row;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Purchase,
    Sale,
    PurchaseReturn,
    SalesReturn,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Purchase => "purchase",
            Kind::Sale => "sale",
            Kind::PurchaseReturn => "purchase_return",
            Kind::SalesReturn => "sales_return",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            Kind::Purchase => "P",
            Kind::Sale => "S",
            Kind::PurchaseReturn => "PR",
            Kind::SalesReturn => "SR",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Purchase => "進貨",
            Kind::Sale => "銷貨",
            Kind::PurchaseReturn => "進貨退出",
            Kind::SalesReturn => "銷貨退回",
        }
    }
    fn is_return(self) -> bool {
        matches!(self, Kind::PurchaseReturn | Kind::SalesReturn)
    }
    fn is_sales_side(self) -> bool {
        matches!(self, Kind::Sale | Kind::SalesReturn)
    }
    /// 庫存方向：進貨與銷貨退回為入庫
    fn stock_in(self) -> bool {
        matches!(self, Kind::Purchase | Kind::SalesReturn)
    }
    fn original(self) -> Option<Kind> {
        match self {
            Kind::PurchaseReturn => Some(Kind::Purchase),
            Kind::SalesReturn => Some(Kind::Sale),
            _ => None,
        }
    }
    fn allowed_formats(self) -> &'static [&'static str] {
        match self {
            Kind::Purchase => &["21", "22", "25"],
            Kind::Sale => &["31", "32", "35"],
            Kind::PurchaseReturn => &["23", "24"],
            Kind::SalesReturn => &["33", "34"],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewLine {
    pub sku: String,
    pub qty: i64,
    /// 未稅單價（系統金額單位）
    pub unit_price: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewTradeDoc {
    pub kind: Kind,
    pub date: NaiveDate,
    pub counterparty_code: Option<String>,
    /// cash 現金、credit 賒帳
    pub payment: String,
    /// 現金收付使用的科目，預設為科目角色 cash
    pub cash_account_code: Option<String>,
    /// 賒帳天數，預設 30
    pub credit_days: Option<u64>,
    /// 退貨對應的原單號
    pub ref_doc_no: Option<String>,
    pub invoice_no: Option<String>,
    pub invoice_format: Option<String>,
    /// 1 應稅、2 零稅率、3 免稅
    pub tax_type: Option<String>,
    /// 進項扣抵代號，預設 1
    pub deduction_code: Option<String>,
    /// 稅額，未填時應稅依 5% 四捨五入
    pub tax: Option<i64>,
    pub lines: Vec<NewLine>,
    pub memo: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TradeDoc {
    pub id: i64,
    pub doc_no: String,
    pub kind: String,
    pub doc_date: String,
    pub counterparty_code: Option<String>,
    pub counterparty_name: Option<String>,
    pub payment: String,
    pub ref_doc_no: Option<String>,
    pub invoice_format: String,
    pub invoice_no: Option<String>,
    pub tax_type: String,
    pub deduction_code: Option<String>,
    pub net: i64,
    pub tax: i64,
    pub total: i64,
    pub cost_total: i64,
    pub entry_no: String,
    pub arap_doc_no: Option<String>,
    pub memo: Option<String>,
    /// 期初庫存單
    pub is_opening: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct TradeLine {
    pub line_no: i64,
    pub sku: String,
    pub name: String,
    pub qty: i64,
    pub unit_price: i64,
    pub amount: i64,
    pub cost_amount: i64,
}

const DOC_SQL: &str = "SELECT d.id, d.doc_no, d.kind, d.doc_date, c.code AS counterparty_code, c.name AS counterparty_name, d.payment,
        r.doc_no AS ref_doc_no, d.invoice_format, d.invoice_no, d.tax_type, d.deduction_code, d.net, d.tax, d.total, d.cost_total,
        e.entry_no, d.arap_doc_no, d.memo, d.is_opening
     FROM trd_documents d
     LEFT JOIN counterparties c ON c.id = d.counterparty_id
     LEFT JOIN trd_documents r ON r.id = d.ref_doc_id
     JOIN journal_entries e ON e.id = d.entry_id";

pub async fn list(ctx: &ModuleContext, kind: Option<&str>, from: Option<&str>, to: Option<&str>) -> ModuleResult<Vec<TradeDoc>> {
    Ok(sqlx::query_as(&format!(
        "{DOC_SQL} WHERE (?1 IS NULL OR d.kind = ?1) AND (?2 IS NULL OR d.doc_date >= ?2) AND (?3 IS NULL OR d.doc_date <= ?3)
         ORDER BY d.doc_date DESC, d.id DESC"
    ))
    .bind(kind)
    .bind(from)
    .bind(to)
    .fetch_all(&ctx.pool)
    .await?)
}

pub async fn get(ctx: &ModuleContext, doc_no: &str) -> ModuleResult<(TradeDoc, Vec<TradeLine>)> {
    let doc: TradeDoc = sqlx::query_as(&format!("{DOC_SQL} WHERE d.doc_no = ?"))
        .bind(doc_no)
        .fetch_optional(&ctx.pool)
        .await?
        .ok_or_else(|| ModuleError::not_found(format!("找不到單據 {doc_no}")))?;
    let lines = sqlx::query_as(
        "SELECT l.line_no, p.sku, p.name, l.qty, l.unit_price, l.amount, l.cost_amount
         FROM trd_document_lines l JOIN trd_products p ON p.id = l.product_id WHERE l.document_id = ? ORDER BY l.line_no",
    )
    .bind(doc.id)
    .fetch_all(&ctx.pool)
    .await?;
    Ok((doc, lines))
}

struct Prepared {
    product_id: i64,
    qty: i64,
    unit_price: i64,
    amount: i64,
    cost: i64,
    /// 進貨退出時，退出金額與帳上成本的差額（轉銷貨成本）
    cost_diff: i64,
}

/// 開立單據並過帳，回傳單號。
pub async fn create(ctx: &ModuleContext, d: &NewTradeDoc) -> ModuleResult<String> {
    let mut tx = ctx.pool.begin().await?;
    let no = create_in_tx(&mut tx, d).await?;
    tx.commit().await?;
    Ok(no)
}

pub async fn create_in_tx(tx: &mut Tx<'_>, d: &NewTradeDoc) -> ModuleResult<String> {
    let kind = d.kind;
    if d.lines.is_empty() {
        return Err(ModuleError::invalid("單據至少需要一個品項"));
    }
    if !matches!(d.payment.as_str(), "cash" | "credit") {
        return Err(ModuleError::invalid("付款方式必須是 cash 或 credit"));
    }
    let tax_type = d.tax_type.clone().unwrap_or_else(|| "1".into());
    if !matches!(tax_type.as_str(), "1" | "2" | "3") {
        return Err(ModuleError::invalid("課稅別必須是 1 應稅、2 零稅率、3 免稅"));
    }

    // 往來對象
    let counterparty: Option<(i64, String, Option<String>)> = match d.counterparty_code.as_deref().filter(|c| !c.is_empty()) {
        Some(code) => Some(
            sqlx::query_as("SELECT id, name, tax_id FROM counterparties WHERE code = ?")
                .bind(code)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(|| ModuleError::not_found(format!("找不到往來對象 {code}")))?,
        ),
        None => None,
    };
    if d.payment == "credit" && counterparty.is_none() {
        return Err(ModuleError::invalid("賒帳必須指定客戶或廠商"));
    }
    if !kind.is_sales_side() && counterparty.is_none() {
        return Err(ModuleError::invalid("進貨必須指定廠商"));
    }

    // 退貨對應原單
    let original: Option<(i64, String, Option<String>, Option<i64>, Option<String>)> = match kind.original() {
        Some(orig_kind) => {
            let no = d.ref_doc_no.as_deref().ok_or_else(|| ModuleError::invalid("退貨必須指定原單號"))?;
            let row: (i64, String, Option<String>, Option<i64>, Option<String>) = sqlx::query_as(
                "SELECT id, kind, payment, counterparty_id, arap_doc_no FROM trd_documents WHERE doc_no = ? AND is_opening = 0",
            )
            .bind(no)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| ModuleError::not_found(format!("找不到原單 {no}")))?;
            if row.1 != orig_kind.as_str() {
                return Err(ModuleError::invalid(format!("{} 必須對應{}單", kind.label(), orig_kind.label())));
            }
            if row.3 != counterparty.as_ref().map(|c| c.0) {
                return Err(ModuleError::invalid("退貨的往來對象必須與原單相同"));
            }
            if d.payment == "credit" && row.2.as_deref() != Some("credit") {
                return Err(ModuleError::invalid("原單是現金交易，退貨請用現金"));
            }
            Some(row)
        }
        None => None,
    };

    // 發票
    let default_format = match kind {
        Kind::Purchase => "21",
        Kind::Sale => {
            if counterparty.as_ref().and_then(|c| c.2.as_ref()).is_some() {
                "31"
            } else {
                "35"
            }
        }
        Kind::PurchaseReturn => "23",
        Kind::SalesReturn => "33",
    };
    let invoice_format = d.invoice_format.clone().unwrap_or_else(|| default_format.into());
    if !kind.allowed_formats().contains(&invoice_format.as_str()) {
        return Err(ModuleError::invalid(format!("{}不能使用格式代號 {invoice_format}", kind.label())));
    }
    let invoice_no = d.invoice_no.as_deref().map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty());
    if let Some(no) = &invoice_no {
        let ok = no.len() == 10 && no[..2].bytes().all(|b| b.is_ascii_uppercase()) && no[2..].bytes().all(|b| b.is_ascii_digit());
        if !ok {
            return Err(ModuleError::invalid(format!("發票號碼 {no} 格式應為 2 個英文字母加 8 位數字")));
        }
    }
    if matches!(kind, Kind::Purchase) && invoice_no.is_none() {
        return Err(ModuleError::invalid("進貨請填寫廠商開立的發票號碼"));
    }
    let deduction_code = if kind.is_sales_side() { None } else { Some(d.deduction_code.clone().unwrap_or_else(|| "1".into())) };

    // 品項與庫存
    let mut prepared = Vec::new();
    for l in &d.lines {
        if l.qty <= 0 || l.unit_price < 0 {
            return Err(ModuleError::invalid("數量必須大於零，單價不能為負"));
        }
        let pid: i64 = sqlx::query_scalar("SELECT id FROM trd_products WHERE sku = ? AND is_active = 1")
            .bind(&l.sku)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| ModuleError::not_found(format!("找不到商品 {}", l.sku)))?;
        prepared.push(Prepared { product_id: pid, qty: l.qty, unit_price: l.unit_price, amount: l.qty * l.unit_price, cost: 0, cost_diff: 0 });
    }

    // 退貨數量不能超過原單剩餘
    if let Some(orig) = &original {
        for p in &prepared {
            let row = sqlx::query(
                "SELECT COALESCE((SELECT SUM(qty) FROM trd_document_lines WHERE document_id = ?1 AND product_id = ?2), 0) AS sold,
                        COALESCE((SELECT SUM(cost_amount) FROM trd_document_lines WHERE document_id = ?1 AND product_id = ?2), 0) AS cost,
                        COALESCE((SELECT SUM(l.qty) FROM trd_document_lines l JOIN trd_documents r ON r.id = l.document_id
                                  WHERE r.ref_doc_id = ?1 AND l.product_id = ?2), 0) AS returned",
            )
            .bind(orig.0)
            .bind(p.product_id)
            .fetch_one(&mut **tx)
            .await?;
            let (sold, returned): (i64, i64) = (row.get("sold"), row.get("returned"));
            let req: i64 = prepared.iter().filter(|x| x.product_id == p.product_id).map(|x| x.qty).sum();
            if req + returned > sold {
                return Err(ModuleError::invalid(format!("退貨數量超過原單可退數量（原 {sold}，已退 {returned}）")));
            }
        }
    }

    let ym = d.date.format("%Y%m").to_string();
    let seq: i64 = sqlx::query_scalar("SELECT COUNT(*) + 1 FROM trd_documents WHERE kind = ? AND substr(doc_date, 1, 7) = ?")
        .bind(kind.as_str())
        .bind(d.date.format("%Y-%m").to_string())
        .fetch_one(&mut **tx)
        .await?;
    let doc_no = format!("{}-{ym}-{seq:04}", kind.prefix());

    // 計算成本（移動加權平均）
    for p in prepared.iter_mut() {
        let last: Option<(String, i64, i64)> = sqlx::query_as(
            "SELECT move_date, balance_qty, balance_cost FROM trd_stock_moves WHERE product_id = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(p.product_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (last_date, bal_qty, bal_cost) = last.unwrap_or((String::new(), 0, 0));
        if d.date.to_string() < last_date {
            return Err(ModuleError::invalid(format!("此商品最後異動日為 {last_date}，不能補登更早日期的單據（移動平均成本會失準）")));
        }
        match kind {
            Kind::Purchase => p.cost = p.amount,
            Kind::Sale => {
                if p.qty > bal_qty {
                    return Err(ModuleError::invalid(format!("庫存不足：目前 {bal_qty}，要出貨 {}", p.qty)));
                }
                p.cost = if p.qty == bal_qty { bal_cost } else { ((bal_cost as i128 * p.qty as i128 + bal_qty as i128 / 2) / bal_qty as i128) as i64 };
            }
            Kind::SalesReturn => {
                // 依原銷貨的單位成本回存
                let (sold_qty, sold_cost): (i64, i64) = sqlx::query_as(
                    "SELECT SUM(qty), SUM(cost_amount) FROM trd_document_lines WHERE document_id = ? AND product_id = ?",
                )
                .bind(original.as_ref().unwrap().0)
                .bind(p.product_id)
                .fetch_one(&mut **tx)
                .await?;
                p.cost = ((sold_cost as i128 * p.qty as i128 + sold_qty as i128 / 2) / sold_qty as i128) as i64;
            }
            Kind::PurchaseReturn => {
                if p.qty > bal_qty {
                    return Err(ModuleError::invalid(format!("庫存不足：目前 {bal_qty}，要退出 {}", p.qty)));
                }
                let removed = if p.qty == bal_qty { bal_cost } else { p.amount.min(bal_cost) };
                p.cost = removed;
                p.cost_diff = p.amount - removed;
            }
        }
    }

    let net: i64 = prepared.iter().map(|p| p.amount).sum();
    if net <= 0 {
        return Err(ModuleError::invalid("金額必須大於零"));
    }
    let tax = match (tax_type.as_str(), d.tax) {
        ("1", Some(t)) => t,
        // 營業稅以元為單位四捨五入
        ("1", None) => {
            let scale = erp_core::money::MINOR_UNIT_SCALE;
            (net * 5 + 50 * scale) / (100 * scale) * scale
        }
        _ => 0,
    };
    if tax < 0 {
        return Err(ModuleError::invalid("稅額不能為負"));
    }
    let total = net + tax;
    let cost_total: i64 = prepared.iter().map(|p| p.cost).sum();
    let cost_diff: i64 = prepared.iter().map(|p| p.cost_diff).sum();

    // 科目
    let inventory = role_code(&mut **tx, "inventory").await?;
    let cogs = role_code(&mut **tx, "cogs").await?;
    let revenue = role_code(&mut **tx, "sales_revenue").await?;
    let sales_return = role_code(&mut **tx, "sales_return").await?;
    let output_tax = role_code(&mut **tx, "output_tax").await?;
    let input_tax = role_code(&mut **tx, "input_tax").await?;
    let ar = role_code(&mut **tx, "ar").await?;
    let ap = role_code(&mut **tx, "ap").await?;
    let cash = match &d.cash_account_code {
        Some(c) if !c.is_empty() => c.clone(),
        _ => role_code(&mut **tx, "cash").await?,
    };

    let cp_name = counterparty.as_ref().map(|c| c.1.clone()).unwrap_or_else(|| "零售客戶".into());
    let desc = format!("{} {cp_name} {doc_no}", kind.label());
    let memo = |l: L| l.memo(doc_no.clone());
    let source = format!("trading:{}", kind.as_str());
    let mut arap_doc_no = None;

    // 主傳票
    let entry_id = match (kind, d.payment.as_str()) {
        (Kind::Purchase, "credit") | (Kind::Sale, "credit") => {
            let (dk, offset) = if kind == Kind::Purchase { (DocKind::Payable, inventory.clone()) } else { (DocKind::Receivable, revenue.clone()) };
            let no = arap::create_document_in_tx(
                tx,
                &NewDocument {
                    kind: dk,
                    counterparty_code: d.counterparty_code.clone().unwrap(),
                    doc_date: d.date,
                    due_date: d.date.checked_add_days(Days::new(d.credit_days.unwrap_or(30))).unwrap(),
                    description: format!("{} {doc_no}", kind.label()),
                    invoice_no: invoice_no.clone(),
                    net: Money(net),
                    tax: Money(tax),
                    offset_account_code: offset,
                    source: source.clone(),
                },
            )
            .await?;
            let id: i64 = sqlx::query_scalar("SELECT entry_id FROM ar_ap_documents WHERE doc_no = ?").bind(&no).fetch_one(&mut **tx).await?;
            arap_doc_no = Some(no);
            id
        }
        _ => {
            // 對方科目：賒帳時為應收或應付，現金時為收付款科目
            let counter_acct = if d.payment == "credit" {
                if kind.is_sales_side() { ar.clone() } else { ap.clone() }
            } else {
                cash.clone()
            };
            let counter = |_: i64| counter_acct.clone();
            let mut lines = Vec::new();
            match kind {
                Kind::Purchase => {
                    lines.push(memo(L::debit(&inventory, Money(net))));
                    if tax > 0 {
                        lines.push(memo(L::debit(&input_tax, Money(tax))));
                    }
                    lines.push(memo(L::credit(&counter(total), Money(total))));
                }
                Kind::Sale => {
                    lines.push(memo(L::debit(&counter(total), Money(total))));
                    lines.push(memo(L::credit(&revenue, Money(net))));
                    if tax > 0 {
                        lines.push(memo(L::credit(&output_tax, Money(tax))));
                    }
                }
                Kind::SalesReturn => {
                    lines.push(memo(L::debit(&sales_return, Money(net))));
                    if tax > 0 {
                        lines.push(memo(L::debit(&output_tax, Money(tax))));
                    }
                    lines.push(memo(L::credit(&counter(total), Money(total))));
                }
                Kind::PurchaseReturn => {
                    lines.push(memo(L::debit(&counter(total), Money(total))));
                    if cost_total > 0 {
                        lines.push(memo(L::credit(&inventory, Money(cost_total))));
                    }
                    if cost_diff > 0 {
                        lines.push(memo(L::credit(&cogs, Money(cost_diff))));
                    } else if cost_diff < 0 {
                        lines.push(memo(L::debit(&cogs, Money(-cost_diff))));
                    }
                    if tax > 0 {
                        lines.push(memo(L::credit(&input_tax, Money(tax))));
                    }
                }
            }
            let posted = post_in_tx(tx, &JournalDraft::new(d.date, desc.clone(), source.clone(), lines)).await?;
            if kind.is_return() && d.payment == "credit" {
                let orig_arap = original.as_ref().and_then(|o| o.4.clone()).ok_or_else(|| ModuleError::invalid("原單沒有應收應付紀錄"))?;
                arap::credit_note_in_tx(tx, &orig_arap, d.date, Money(total), posted.id).await?;
            }
            posted.id
        }
    };

    // 銷貨成本傳票（銷貨、銷貨退回）
    let cost_entry_id = match kind {
        Kind::Sale | Kind::SalesReturn if cost_total > 0 => {
            let lines = if kind == Kind::Sale {
                vec![memo(L::debit(&cogs, Money(cost_total))), memo(L::credit(&inventory, Money(cost_total)))]
            } else {
                vec![memo(L::debit(&inventory, Money(cost_total))), memo(L::credit(&cogs, Money(cost_total)))]
            };
            let label = if kind == Kind::Sale { "結轉銷貨成本" } else { "退貨成本回存" };
            Some(post_in_tx(tx, &JournalDraft::new(d.date, format!("{label} {doc_no}"), source.clone(), lines)).await?.id)
        }
        _ => None,
    };

    let doc_id: i64 = sqlx::query_scalar(
        "INSERT INTO trd_documents (doc_no, kind, doc_date, counterparty_id, payment, ref_doc_id, invoice_format, invoice_no, tax_type,
                                    deduction_code, net, tax, total, cost_total, entry_id, cost_entry_id, arap_doc_no, memo)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&doc_no)
    .bind(kind.as_str())
    .bind(d.date.to_string())
    .bind(counterparty.as_ref().map(|c| c.0))
    .bind(&d.payment)
    .bind(original.as_ref().map(|o| o.0))
    .bind(&invoice_format)
    .bind(&invoice_no)
    .bind(&tax_type)
    .bind(&deduction_code)
    .bind(net)
    .bind(tax)
    .bind(total)
    .bind(cost_total)
    .bind(entry_id)
    .bind(cost_entry_id)
    .bind(&arap_doc_no)
    .bind(d.memo.as_deref())
    .fetch_one(&mut **tx)
    .await?;

    for (i, p) in prepared.iter().enumerate() {
        sqlx::query(
            "INSERT INTO trd_document_lines (document_id, line_no, product_id, qty, unit_price, amount, cost_amount) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(doc_id)
        .bind(i as i64 + 1)
        .bind(p.product_id)
        .bind(p.qty)
        .bind(p.unit_price)
        .bind(p.amount)
        .bind(p.cost)
        .execute(&mut **tx)
        .await?;
        let (bq, bc): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE((SELECT balance_qty FROM trd_stock_moves WHERE product_id = ?1 ORDER BY id DESC LIMIT 1), 0),
                    COALESCE((SELECT balance_cost FROM trd_stock_moves WHERE product_id = ?1 ORDER BY id DESC LIMIT 1), 0)",
        )
        .bind(p.product_id)
        .fetch_one(&mut **tx)
        .await?;
        let (q, c) = if kind.stock_in() { (p.qty, p.cost) } else { (-p.qty, -p.cost) };
        sqlx::query(
            "INSERT INTO trd_stock_moves (product_id, document_id, move_date, qty, cost_amount, balance_qty, balance_cost) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(p.product_id)
        .bind(doc_id)
        .bind(d.date.to_string())
        .bind(q)
        .bind(c)
        .bind(bq + q)
        .bind(bc + c)
        .execute(&mut **tx)
        .await?;
    }
    Ok(doc_no)
}

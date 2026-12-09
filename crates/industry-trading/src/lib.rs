//! 買賣業模組。M0 只示範一條過帳規則：含稅現金銷貨。

use chrono::NaiveDate;
use erp_core::Money;
use erp_module_api::{IndustryModule, JournalDraft, JournalLineDraft, ModuleInfo, PostingRule};
use serde::Deserialize;

pub struct TradingModule;

impl IndustryModule for TradingModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo { code: "trading", name: "買賣業", version: env!("CARGO_PKG_VERSION") }
    }

    fn posting_rules(&self) -> Vec<Box<dyn PostingRule>> {
        vec![Box::new(CashSale)]
    }
}

/// 含稅現金銷貨：借 現金，貸 銷貨收入、銷項稅額。
pub struct CashSale;

#[derive(Deserialize)]
struct CashSaleDoc {
    date: NaiveDate,
    description: String,
    net: i64,
    tax: i64,
}

fn line(code: &str, debit: i64, credit: i64) -> JournalLineDraft {
    if debit > 0 {
        JournalLineDraft::debit(code, Money(debit))
    } else {
        JournalLineDraft::credit(code, Money(credit))
    }
}

impl PostingRule for CashSale {
    fn code(&self) -> &'static str {
        "trading:cash_sale"
    }

    fn to_journal(&self, document: &serde_json::Value) -> Result<JournalDraft, String> {
        let doc: CashSaleDoc = serde_json::from_value(document.clone()).map_err(|e| e.to_string())?;
        let mut lines = vec![line("1101", doc.net + doc.tax, 0), line("4101", 0, doc.net)];
        if doc.tax > 0 {
            lines.push(line("2204", 0, doc.tax));
        }
        Ok(JournalDraft::new(doc.date, doc.description, self.code(), lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cash_sale_is_balanced() {
        let doc = serde_json::json!({"date": "2026-12-09", "description": "門市銷貨", "net": 1000, "tax": 50});
        let draft = CashSale.to_journal(&doc).unwrap();
        draft.validate().unwrap();
        assert_eq!(draft.lines.len(), 3);
    }
}

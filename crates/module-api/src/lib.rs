//! 產業模組介面。
//!
//! 每個產業模組（買賣、服務、餐飲、製造、營建…）實作 [`IndustryModule`]。
//! 模組可以有自己的資料表與畫面，但寫帳時只能透過 [`PostingRule`]
//! 產生 [`JournalDraft`]，交給核心的 `Ledger::post` 驗證並過帳。

pub use erp_core::journal::{JournalDraft, JournalLineDraft};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    /// 模組代碼，例如 "trading"。
    pub code: &'static str,
    /// 顯示名稱，例如 "買賣業"。
    pub name: &'static str,
    pub version: &'static str,
}

/// 業務單據轉成傳票的規則。
pub trait PostingRule: Send + Sync {
    /// 規則代碼，會寫入傳票的 source，例如 "trading:cash_sale"。
    fn code(&self) -> &'static str;
    /// 依據單據內容（JSON）產生傳票草稿。
    fn to_journal(&self, document: &serde_json::Value) -> Result<JournalDraft, String>;
}

pub trait IndustryModule: Send + Sync {
    fn info(&self) -> ModuleInfo;
    /// 模組自有資料表的 SQL migration（依序執行）。M0 尚未接上執行器。
    fn migrations(&self) -> &'static [&'static str] {
        &[]
    }
    fn posting_rules(&self) -> Vec<Box<dyn PostingRule>>;
}

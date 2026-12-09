//! 會計核心。
//!
//! 這一層只放商業規則與資料存取，不知道 HTTP、Tauri 或任何傳輸方式。
//! 產業模組只能產生 [`journal::JournalDraft`]，交由 [`service::Ledger`] 驗證並過帳。

pub mod arap;
pub mod backup;
pub mod books;
pub mod chart;
pub mod custom_fields;
pub mod db;
pub mod dimensions;
pub mod error;
pub mod journal;
pub mod modules;
pub mod opening;
pub mod money;
pub mod reports;
pub mod sample;
pub mod service;
pub mod settings;

pub use error::{CoreError, CoreResult};
pub use money::Money;

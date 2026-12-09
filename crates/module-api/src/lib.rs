//! 產業模組介面。
//!
//! 每個產業模組（買賣、服務、餐飲、製造、營建…）實作 [`IndustryModule`]：
//! - 自己的資料表（[`IndustryModule::migrations`]，由核心依版本執行一次）
//! - 追加的科目與科目角色（[`IndustryModule::chart`]）
//! - 側欄選單（[`IndustryModule::menu`]），前端依此動態顯示
//! - 指令（[`IndustryModule::handle`]），與傳輸層無關，HTTP 或 Tauri 都能轉呼叫
//!
//! 模組寫帳時只能透過 [`ModuleContext`] 提供的核心服務（傳票過帳、應收應付），
//! 不直接寫入傳票資料表；資料庫 trigger 也會擋下任何違反會計規則的寫入。

pub mod vat401;

pub use async_trait::async_trait;
pub use erp_core;
pub use erp_core::chart::ChartTemplate;
pub use erp_core::journal::{JournalDraft, JournalLineDraft};
pub use erp_core::modules::ModuleMigration;

use erp_core::arap::ArAp;
use erp_core::service::Ledger;
use erp_core::{settings, CoreError};
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    /// 模組代碼，例如 "trading"。
    pub code: &'static str,
    /// 顯示名稱，例如 "買賣業"。
    pub name: &'static str,
    pub description: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct MenuItem {
    /// 前端路由，例如 "/m/trading/documents"。
    pub path: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

/// 模組可使用的核心服務。
#[derive(Clone)]
pub struct ModuleContext {
    pub pool: SqlitePool,
    pub ledger: Ledger,
    pub arap: ArAp,
}

impl ModuleContext {
    pub fn new(pool: SqlitePool) -> Self {
        Self { ledger: Ledger::new(pool.clone()), arap: ArAp::new(pool.clone()), pool }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ErrorKind {
    NotFound,
    Invalid,
    Conflict,
    Internal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleError {
    pub kind: ErrorKind,
    pub message: String,
}

impl ModuleError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self { kind: ErrorKind::Invalid, message: msg.into() }
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self { kind: ErrorKind::NotFound, message: msg.into() }
    }
    pub fn unknown_command(cmd: &str) -> Self {
        Self::not_found(format!("模組沒有指令 {cmd}"))
    }
}

impl std::fmt::Display for ModuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<CoreError> for ModuleError {
    fn from(e: CoreError) -> Self {
        let kind = match &e {
            CoreError::Db(sqlx::Error::Database(_)) => ErrorKind::Conflict,
            CoreError::Db(_) | CoreError::Migrate(_) => ErrorKind::Internal,
            CoreError::PeriodClosed(_) | CoreError::EntryPosted(_) | CoreError::AlreadyReversed(_) => ErrorKind::Conflict,
            CoreError::EntryNotFound(_) | CoreError::DocumentNotFound(_) | CoreError::CounterpartyNotFound(_) => ErrorKind::NotFound,
            _ => ErrorKind::Invalid,
        };
        Self { kind, message: e.to_string() }
    }
}

impl From<sqlx::Error> for ModuleError {
    fn from(e: sqlx::Error) -> Self {
        CoreError::from(e).into()
    }
}

impl From<serde_json::Error> for ModuleError {
    fn from(e: serde_json::Error) -> Self {
        Self::invalid(format!("輸入格式錯誤：{e}"))
    }
}

pub type ModuleResult<T> = Result<T, ModuleError>;

/// 指令回傳：JSON 或檔案（例如申報媒體檔）。
pub enum Output {
    Json(Value),
    File { filename: String, content_type: &'static str, bytes: Vec<u8> },
}

impl<T: Serialize> From<T> for Output {
    fn from(v: T) -> Self {
        Output::Json(serde_json::to_value(v).unwrap_or(Value::Null))
    }
}

#[async_trait]
pub trait IndustryModule: Send + Sync {
    fn info(&self) -> ModuleInfo;
    fn migrations(&self) -> &'static [ModuleMigration] {
        &[]
    }
    fn chart(&self) -> Option<ChartTemplate> {
        None
    }
    fn menu(&self) -> Vec<MenuItem> {
        vec![]
    }
    /// 執行指令。`input` 為 JSON 物件（GET 時是查詢參數）。
    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output>;
}

/// 啟用（切換到）一個產業模組：建立模組資料表、追加科目與角色、設為目前產業。
/// 原本模組的資料會保留，切換回去即可繼續使用。
pub async fn activate(ctx: &ModuleContext, module: &dyn IndustryModule) -> ModuleResult<()> {
    let info = module.info();
    erp_core::modules::run_migrations(&ctx.pool, info.code, module.migrations()).await?;
    if let Some(tpl) = module.chart() {
        erp_core::chart::apply_template(&ctx.pool, &tpl, true).await?;
    }
    settings::set(&ctx.pool, "industry", info.code).await?;
    Ok(())
}

/// 讀取 JSON 輸入裡的字串參數。
pub fn arg<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

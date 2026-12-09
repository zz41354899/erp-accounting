use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("傳票借貸不平衡：借方 {debit}，貸方 {credit}")]
    Unbalanced { debit: i64, credit: i64 },
    #[error("傳票至少需要兩筆分錄")]
    TooFewLines,
    #[error("分錄金額必須大於零，且借貸只能擇一")]
    InvalidLine,
    #[error("會計期間 {0} 已關帳，不能再寫入")]
    PeriodClosed(String),
    #[error("找不到科目：{0}")]
    AccountNotFound(String),
    #[error("科目 {0} 不是可記帳的明細科目")]
    AccountNotPostable(String),
    #[error("找不到傳票：{0}")]
    EntryNotFound(String),
    #[error("傳票 {0} 已過帳，不能修改")]
    EntryPosted(String),
    #[error("傳票 {0} 已經沖銷過或本身是沖銷傳票")]
    AlreadyReversed(String),
    #[error("科目角色 {0} 尚未設定")]
    RoleNotSet(String),
    #[error("找不到分析維度：{0}")]
    DimensionNotFound(String),
    #[error("自訂欄位 {field}：{reason}")]
    CustomField { field: String, reason: String },
    #[error("找不到往來對象：{0}")]
    CounterpartyNotFound(String),
    #[error("找不到單據：{0}")]
    DocumentNotFound(String),
    #[error("沖帳金額 {amount} 超過未沖餘額 {open}")]
    OverSettlement { amount: i64, open: i64 },
    #[error("資料不正確：{0}")]
    Invalid(String),
    #[error("資料庫錯誤：{0}")]
    Db(#[from] sqlx::Error),
    #[error("資料庫遷移錯誤：{0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

impl CoreError {
    /// 資料庫 trigger 擋下的動作（RAISE(ABORT)）轉成較易懂的錯誤。
    pub fn is_constraint(&self) -> bool {
        matches!(self, CoreError::Db(sqlx::Error::Database(_)))
    }
}

pub type CoreResult<T> = Result<T, CoreError>;

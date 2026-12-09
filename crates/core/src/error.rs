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
    #[error("科目 {0} 不是明細科目，不能直接記帳")]
    AccountNotPostable(String),
    #[error("資料庫錯誤：{0}")]
    Db(#[from] sqlx::Error),
    #[error("資料庫遷移錯誤：{0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

pub type CoreResult<T> = Result<T, CoreError>;

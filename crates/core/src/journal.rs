use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult, Money};

/// 一筆分錄明細。借方與貸方只能擇一大於零。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalLineDraft {
    pub account_code: String,
    #[serde(default)]
    pub debit: Money,
    #[serde(default)]
    pub credit: Money,
    #[serde(default)]
    pub memo: Option<String>,
    /// 分析維度：維度類別代碼 → 維度值代碼，例如 {"dept": "SALES"}。
    #[serde(default)]
    pub dimensions: BTreeMap<String, String>,
}

impl JournalLineDraft {
    pub fn debit(code: &str, amount: Money) -> Self {
        Self { account_code: code.into(), debit: amount, credit: Money::ZERO, memo: None, dimensions: BTreeMap::new() }
    }
    pub fn credit(code: &str, amount: Money) -> Self {
        Self { account_code: code.into(), debit: Money::ZERO, credit: amount, memo: None, dimensions: BTreeMap::new() }
    }
    pub fn memo(mut self, memo: impl Into<String>) -> Self {
        self.memo = Some(memo.into());
        self
    }
    pub fn dim(mut self, ty: &str, value: &str) -> Self {
        self.dimensions.insert(ty.into(), value.into());
        self
    }
}

/// 傳票草稿。產業模組、匯入工具與 UI 都只產生這個結構，
/// 由核心驗證後過帳。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalDraft {
    pub date: NaiveDate,
    pub description: String,
    /// 來源，例如 "manual"、"trading:cash_sale"。
    #[serde(default = "default_source")]
    pub source: String,
    pub lines: Vec<JournalLineDraft>,
    /// 自訂欄位值。
    #[serde(default = "empty_object")]
    pub extra: serde_json::Value,
}

fn default_source() -> String {
    "manual".into()
}

pub(crate) fn empty_object() -> serde_json::Value {
    serde_json::Value::Object(Default::default())
}

impl JournalDraft {
    pub fn new(date: NaiveDate, description: impl Into<String>, source: impl Into<String>, lines: Vec<JournalLineDraft>) -> Self {
        Self { date, description: description.into(), source: source.into(), lines, extra: empty_object() }
    }

    /// 只檢查分錄格式（草稿可以不平衡）。
    pub fn validate_lines(&self) -> CoreResult<()> {
        if self.description.trim().is_empty() {
            return Err(CoreError::Invalid("摘要必填".into()));
        }
        for l in &self.lines {
            let ok = (l.debit.0 > 0 && l.credit.0 == 0) || (l.credit.0 > 0 && l.debit.0 == 0);
            if !ok {
                return Err(CoreError::InvalidLine);
            }
        }
        Ok(())
    }

    /// 過帳前的完整檢查：格式與借貸平衡。
    pub fn validate(&self) -> CoreResult<()> {
        self.validate_lines()?;
        if self.lines.len() < 2 {
            return Err(CoreError::TooFewLines);
        }
        let debit: i64 = self.lines.iter().map(|l| l.debit.0).sum();
        let credit: i64 = self.lines.iter().map(|l| l.credit.0).sum();
        if debit != credit {
            return Err(CoreError::Unbalanced { debit, credit });
        }
        Ok(())
    }

    /// 期間代碼，格式 YYYY-MM。
    pub fn period(&self) -> String {
        self.date.format("%Y-%m").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(lines: Vec<JournalLineDraft>) -> JournalDraft {
        JournalDraft::new(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap(), "test", "manual", lines)
    }

    #[test]
    fn balanced_ok() {
        assert!(draft(vec![JournalLineDraft::debit("1101", Money(100)), JournalLineDraft::credit("4101", Money(100))]).validate().is_ok());
    }

    #[test]
    fn unbalanced_rejected() {
        assert!(matches!(
            draft(vec![JournalLineDraft::debit("1101", Money(100)), JournalLineDraft::credit("4101", Money(90))]).validate(),
            Err(CoreError::Unbalanced { .. })
        ));
    }

    #[test]
    fn both_sides_rejected() {
        let mut l = JournalLineDraft::debit("1101", Money(100));
        l.credit = Money(100);
        assert!(matches!(draft(vec![l, JournalLineDraft::credit("4101", Money(100))]).validate(), Err(CoreError::InvalidLine)));
    }
}

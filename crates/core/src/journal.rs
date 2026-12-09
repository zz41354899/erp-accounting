use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult, Money};

/// 一筆分錄明細。借方與貸方只能擇一大於零。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalLineDraft {
    pub account_code: String,
    pub debit: Money,
    pub credit: Money,
    pub memo: Option<String>,
}

/// 傳票草稿。產業模組、匯入工具與 UI 都只產生這個結構，
/// 由核心驗證後過帳。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalDraft {
    pub date: NaiveDate,
    pub description: String,
    /// 來源，例如 "manual"、"industry-trading:sales"。
    pub source: String,
    pub lines: Vec<JournalLineDraft>,
}

impl JournalDraft {
    /// 檢查分錄格式與借貸平衡（不碰資料庫的部分）。
    pub fn validate(&self) -> CoreResult<()> {
        if self.lines.len() < 2 {
            return Err(CoreError::TooFewLines);
        }
        for l in &self.lines {
            let ok = (l.debit.0 > 0 && l.credit.0 == 0) || (l.credit.0 > 0 && l.debit.0 == 0);
            if !ok {
                return Err(CoreError::InvalidLine);
            }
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

    fn line(code: &str, d: i64, c: i64) -> JournalLineDraft {
        JournalLineDraft { account_code: code.into(), debit: Money(d), credit: Money(c), memo: None }
    }

    fn draft(lines: Vec<JournalLineDraft>) -> JournalDraft {
        JournalDraft {
            date: NaiveDate::from_ymd_opt(2026, 12, 9).unwrap(),
            description: "test".into(),
            source: "manual".into(),
            lines,
        }
    }

    #[test]
    fn balanced_ok() {
        assert!(draft(vec![line("1111", 100, 0), line("4111", 0, 100)]).validate().is_ok());
    }

    #[test]
    fn unbalanced_rejected() {
        assert!(matches!(
            draft(vec![line("1111", 100, 0), line("4111", 0, 90)]).validate(),
            Err(CoreError::Unbalanced { .. })
        ));
    }

    #[test]
    fn both_sides_rejected() {
        assert!(matches!(
            draft(vec![line("1111", 100, 100), line("4111", 0, 0)]).validate(),
            Err(CoreError::InvalidLine)
        ));
    }
}

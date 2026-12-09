use serde::{Deserialize, Serialize};

/// 金額，以整數儲存，避免浮點誤差。
///
/// 金額單位（元或分）尚待決定。所有換算都經過 [`MINOR_UNIT_SCALE`]，
/// 定案後只需改這個常數（元 = 1，分 = 100）。
pub const MINOR_UNIT_SCALE: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Money = Money(0);

    pub fn from_major(units: i64) -> Self {
        Money(units * MINOR_UNIT_SCALE)
    }

    pub fn checked_add(self, other: Money) -> Option<Money> {
        self.0.checked_add(other.0).map(Money)
    }
}

impl std::ops::Add for Money {
    type Output = Money;
    fn add(self, rhs: Money) -> Money {
        Money(self.0 + rhs.0)
    }
}

impl std::iter::Sum for Money {
    fn sum<I: Iterator<Item = Money>>(iter: I) -> Money {
        iter.fold(Money::ZERO, |a, b| a + b)
    }
}

/// 顯示為千分位、依 MINOR_UNIT_SCALE 決定小數位，例如 1,234.50
impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let neg = self.0 < 0;
        let abs = self.0.unsigned_abs();
        let scale = MINOR_UNIT_SCALE as u64;
        let int = (abs / scale).to_string();
        let mut grouped = String::new();
        for (i, ch) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        let digits = scale.to_string().len() - 1;
        if neg {
            f.write_str("-")?;
        }
        if digits == 0 {
            write!(f, "{grouped}")
        } else {
            write!(f, "{grouped}.{:0width$}", abs % scale, width = digits)
        }
    }
}

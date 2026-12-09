//! 範例帳：一家小型買賣業公司 2025 年全年交易。
//! 用於 M2 對帳測試，也可在畫面上載入成示範公司。

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::journal::{JournalDraft, JournalLineDraft};
use crate::money::MINOR_UNIT_SCALE;
use crate::service::Ledger;
use crate::{dimensions, settings, CoreError, CoreResult, Money};

pub const SAMPLE_2025: &str = include_str!("../samples/sample-2025.json");

#[derive(Deserialize)]
struct Sample {
    company: String,
    dimensions: BTreeMap<String, SampleDim>,
    entries: Vec<SampleEntry>,
}

#[derive(Deserialize)]
struct SampleDim {
    name: String,
    values: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct SampleEntry {
    date: NaiveDate,
    description: String,
    #[serde(default)]
    lines: Vec<SampleLine>,
    reverse_of: Option<usize>,
}

#[derive(Deserialize)]
struct SampleLine {
    account: String,
    debit: i64,
    credit: i64,
    dim: Option<String>,
}

/// 載入範例帳（資料庫必須還沒有任何傳票）。
pub async fn load_sample_2025(pool: &SqlitePool) -> CoreResult<usize> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries").fetch_one(pool).await?;
    if n > 0 {
        return Err(CoreError::Invalid("已有傳票，不能載入範例帳".into()));
    }
    let sample: Sample = serde_json::from_str(SAMPLE_2025).map_err(|e| CoreError::Invalid(e.to_string()))?;
    settings::set(pool, "company_name", &sample.company).await?;
    for (code, d) in &sample.dimensions {
        if dimensions::types(pool).await?.iter().all(|t| &t.code != code) {
            dimensions::create_type(pool, code, &d.name).await?;
        }
        let existing = dimensions::values(pool, Some(code)).await?;
        for (vc, vn) in &d.values {
            if existing.iter().all(|v| &v.code != vc) {
                dimensions::create_value(pool, code, vc, vn).await?;
            }
        }
    }
    let ledger = Ledger::new(pool.clone());
    let mut ids = Vec::new();
    for e in &sample.entries {
        let id = if let Some(i) = e.reverse_of {
            ledger.reverse(ids[i], e.date, Some(e.description.clone())).await?.id
        } else {
            let lines = e
                .lines
                .iter()
                .map(|l| {
                    let mut line = if l.debit > 0 {
                        JournalLineDraft::debit(&l.account, Money(l.debit * MINOR_UNIT_SCALE))
                    } else {
                        JournalLineDraft::credit(&l.account, Money(l.credit * MINOR_UNIT_SCALE))
                    };
                    if let Some((t, v)) = l.dim.as_deref().and_then(|d| d.split_once(':')) {
                        line = line.dim(t, v);
                    }
                    line
                })
                .collect();
            ledger.post(&JournalDraft::new(e.date, e.description.clone(), "sample", lines)).await?.id
        };
        ids.push(id);
    }
    Ok(ids.len())
}

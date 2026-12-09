//! 會計科目、科目範本與科目角色。

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, SqlitePool};

use crate::custom_fields::{self, Entity};
use crate::journal::empty_object;
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub kind: String,
    pub normal_side: String,
    pub parent_id: Option<i64>,
    pub is_postable: bool,
    pub is_active: bool,
    #[sqlx(json)]
    pub extra: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TemplateAccount {
    pub code: String,
    pub name: String,
    pub kind: String,
    pub parent: Option<String>,
    /// 正常餘額方向，未填時依類別推定（資產、費用為借，其他為貸）。
    pub side: Option<String>,
}

/// 科目範本：基本科目表或產業模組追加的科目。
#[derive(Debug, Clone, Deserialize)]
pub struct ChartTemplate {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub accounts: Vec<TemplateAccount>,
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
}

pub const TW_GENERAL: &str = include_str!("../templates/tw-general.json");

pub fn tw_general() -> ChartTemplate {
    serde_json::from_str(TW_GENERAL).expect("內建科目範本格式錯誤")
}

pub fn default_side(kind: &str) -> &'static str {
    match kind {
        "asset" | "expense" => "debit",
        _ => "credit",
    }
}

/// 套用科目範本。已存在的科目代碼不覆蓋；被其他科目當作上層的科目設為彙總科目。
/// `override_roles` 為 true 時覆蓋既有角色設定（產業模組切換時使用）。
pub async fn apply_template(pool: &SqlitePool, tpl: &ChartTemplate, override_roles: bool) -> CoreResult<usize> {
    let parents: HashSet<&str> = tpl.accounts.iter().filter_map(|a| a.parent.as_deref()).collect();
    let mut tx = pool.begin().await?;
    let mut added = 0;
    for a in &tpl.accounts {
        let side = a.side.clone().unwrap_or_else(|| default_side(&a.kind).to_string());
        let parent_id: Option<i64> = match &a.parent {
            Some(p) => Some(
                sqlx::query_scalar("SELECT id FROM accounts WHERE code = ?")
                    .bind(p)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| CoreError::AccountNotFound(p.clone()))?,
            ),
            None => None,
        };
        let res = sqlx::query(
            "INSERT OR IGNORE INTO accounts (code, name, kind, normal_side, parent_id, is_postable) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.code)
        .bind(&a.name)
        .bind(&a.kind)
        .bind(&side)
        .bind(parent_id)
        .bind(!parents.contains(a.code.as_str()))
        .execute(&mut *tx)
        .await?;
        added += res.rows_affected() as usize;
    }
    for (role, code) in &tpl.roles {
        let sql = if override_roles {
            "INSERT INTO account_roles (role, account_id) SELECT ?, id FROM accounts WHERE code = ?
             ON CONFLICT(role) DO UPDATE SET account_id = excluded.account_id"
        } else {
            "INSERT OR IGNORE INTO account_roles (role, account_id) SELECT ?, id FROM accounts WHERE code = ?"
        };
        sqlx::query(sql).bind(role).bind(code).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO audit_log (action, entity, detail) VALUES ('chart.apply_template', 'account', json_object('template', ?, 'added', ?))")
        .bind(&tpl.code)
        .bind(added as i64)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(added)
}

/// 用角色找科目代碼，例如 "ar" → "1171"。
pub async fn role_code<'e, E>(exec: E, role: &str) -> CoreResult<String>
where
    E: sqlx::Executor<'e, Database = Sqlite>,
{
    sqlx::query_scalar("SELECT a.code FROM account_roles r JOIN accounts a ON a.id = r.account_id WHERE r.role = ?")
        .bind(role)
        .fetch_optional(exec)
        .await?
        .ok_or_else(|| CoreError::RoleNotSet(role.into()))
}

pub async fn roles(pool: &SqlitePool) -> CoreResult<BTreeMap<String, String>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT r.role, a.code FROM account_roles r JOIN accounts a ON a.id = r.account_id ORDER BY r.role")
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().collect())
}

pub async fn set_role(pool: &SqlitePool, role: &str, code: &str) -> CoreResult<()> {
    let id: i64 = sqlx::query_scalar("SELECT id FROM accounts WHERE code = ? AND is_postable = 1")
        .bind(code)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::AccountNotPostable(code.into()))?;
    sqlx::query("INSERT INTO account_roles (role, account_id) VALUES (?, ?) ON CONFLICT(role) DO UPDATE SET account_id = excluded.account_id")
        .bind(role)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn accounts(pool: &SqlitePool, include_inactive: bool) -> CoreResult<Vec<Account>> {
    let sql = if include_inactive {
        "SELECT id, code, name, kind, normal_side, parent_id, is_postable, is_active, extra FROM accounts ORDER BY code"
    } else {
        "SELECT id, code, name, kind, normal_side, parent_id, is_postable, is_active, extra FROM accounts WHERE is_active = 1 ORDER BY code"
    };
    Ok(sqlx::query_as::<_, Account>(sql).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewAccount {
    pub code: String,
    pub name: String,
    pub kind: Option<String>,
    pub parent_code: Option<String>,
    pub normal_side: Option<String>,
    #[serde(default = "empty_object")]
    pub extra: serde_json::Value,
}

/// 新增明細科目。上層科目若原本可記帳且尚無分錄，會自動轉為彙總科目。
pub async fn create_account(pool: &SqlitePool, a: &NewAccount) -> CoreResult<Account> {
    if a.code.trim().is_empty() || a.name.trim().is_empty() {
        return Err(CoreError::Invalid("科目代碼與名稱必填".into()));
    }
    custom_fields::validate(pool, Entity::Account, &a.extra).await?;
    let mut tx = pool.begin().await?;
    let (parent_id, parent_kind): (Option<i64>, Option<String>) = match &a.parent_code {
        Some(p) if !p.is_empty() => {
            let (id, kind): (i64, String) = sqlx::query_as("SELECT id, kind FROM accounts WHERE code = ?")
                .bind(p)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| CoreError::AccountNotFound(p.clone()))?;
            (Some(id), Some(kind))
        }
        _ => (None, None),
    };
    let kind = a.kind.clone().or(parent_kind).ok_or_else(|| CoreError::Invalid("必須指定科目類別或上層科目".into()))?;
    let side = a.normal_side.clone().unwrap_or_else(|| default_side(&kind).into());
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (code, name, kind, normal_side, parent_id, is_postable, extra) VALUES (?, ?, ?, ?, ?, 1, ?) RETURNING id",
    )
    .bind(a.code.trim())
    .bind(a.name.trim())
    .bind(&kind)
    .bind(&side)
    .bind(parent_id)
    .bind(a.extra.to_string())
    .fetch_one(&mut *tx)
    .await?;
    if let Some(pid) = parent_id {
        // 有分錄的上層科目會被 trigger 擋下，這裡轉成較清楚的錯誤
        sqlx::query("UPDATE accounts SET is_postable = 0 WHERE id = ? AND is_postable = 1")
            .bind(pid)
            .execute(&mut *tx)
            .await
            .map_err(|_| CoreError::Invalid("上層科目已有分錄，不能再新增子科目".into()))?;
    }
    tx.commit().await?;
    Ok(sqlx::query_as::<_, Account>(
        "SELECT id, code, name, kind, normal_side, parent_id, is_postable, is_active, extra FROM accounts WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await?)
}

#[derive(Debug, Clone, Deserialize)]
pub struct AccountUpdate {
    pub name: Option<String>,
    pub is_active: Option<bool>,
    pub extra: Option<serde_json::Value>,
}

pub async fn update_account(pool: &SqlitePool, code: &str, u: &AccountUpdate) -> CoreResult<()> {
    if let Some(extra) = &u.extra {
        custom_fields::validate(pool, Entity::Account, extra).await?;
    }
    let res = sqlx::query(
        "UPDATE accounts SET name = COALESCE(?, name), is_active = COALESCE(?, is_active), extra = COALESCE(?, extra) WHERE code = ?",
    )
    .bind(u.name.as_deref())
    .bind(u.is_active)
    .bind(u.extra.as_ref().map(|e| e.to_string()))
    .bind(code)
    .execute(pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(CoreError::AccountNotFound(code.into()));
    }
    Ok(())
}

/// 第一次開啟資料庫時，套用台灣一般商業科目表。
pub async fn ensure_initialized(pool: &SqlitePool) -> CoreResult<()> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts").fetch_one(pool).await?;
    if n == 0 {
        apply_template(pool, &tw_general(), true).await?;
        for (k, v) in [("company_name", "我的公司"), ("company_tax_id", ""), ("industry", "")] {
            sqlx::query("INSERT OR IGNORE INTO settings (key, value) VALUES (?, ?)").bind(k).bind(v).execute(pool).await?;
        }
    }
    Ok(())
}

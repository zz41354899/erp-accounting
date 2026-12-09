//! 自訂欄位：使用者定義欄位，值存在各主檔的 extra JSON 裡。

use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entity {
    Account,
    Counterparty,
    JournalEntry,
}

impl Entity {
    pub fn as_str(self) -> &'static str {
        match self {
            Entity::Account => "account",
            Entity::Counterparty => "counterparty",
            Entity::JournalEntry => "journal_entry",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct FieldDef {
    #[serde(default)]
    pub id: i64,
    pub entity: String,
    pub key: String,
    pub label: String,
    /// text / number / date / bool / select
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    #[sqlx(json)]
    pub options: Vec<String>,
}

pub async fn list(pool: &SqlitePool, entity: Option<Entity>) -> CoreResult<Vec<FieldDef>> {
    list_conn(&mut *pool.acquire().await?, entity).await
}

async fn list_conn(conn: &mut SqliteConnection, entity: Option<Entity>) -> CoreResult<Vec<FieldDef>> {
    let mut q = String::from("SELECT id, entity, key, label, field_type, required, options FROM custom_field_defs");
    if entity.is_some() {
        q.push_str(" WHERE entity = ?");
    }
    q.push_str(" ORDER BY entity, id");
    let mut query = sqlx::query_as::<_, FieldDef>(&q);
    if let Some(e) = entity {
        query = query.bind(e.as_str());
    }
    Ok(query.fetch_all(conn).await?)
}

pub async fn create(pool: &SqlitePool, d: &FieldDef) -> CoreResult<FieldDef> {
    if d.field_type == "select" && d.options.is_empty() {
        return Err(CoreError::Invalid("選單欄位需要至少一個選項".into()));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO custom_field_defs (entity, key, label, field_type, required, options) VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&d.entity)
    .bind(&d.key)
    .bind(&d.label)
    .bind(&d.field_type)
    .bind(d.required)
    .bind(serde_json::to_string(&d.options).unwrap())
    .fetch_one(pool)
    .await?;
    sqlx::query("INSERT INTO audit_log (action, entity, entity_id, detail) VALUES ('custom_field.create', 'custom_field', ?, json_object('entity', ?, 'key', ?))")
        .bind(id)
        .bind(&d.entity)
        .bind(&d.key)
        .execute(pool)
        .await?;
    Ok(FieldDef { id, ..d.clone() })
}

/// 依欄位定義檢查 extra JSON：必填、型別、選項；不允許未定義的欄位。
pub async fn validate(pool: &SqlitePool, entity: Entity, extra: &serde_json::Value) -> CoreResult<()> {
    validate_conn(&mut *pool.acquire().await?, entity, extra).await
}

pub async fn validate_conn(conn: &mut SqliteConnection, entity: Entity, extra: &serde_json::Value) -> CoreResult<()> {
    let obj = extra.as_object().ok_or_else(|| CoreError::Invalid("自訂欄位必須是物件".into()))?;
    let defs = list_conn(conn, Some(entity)).await?;
    let err = |field: &str, reason: &str| CoreError::CustomField { field: field.into(), reason: reason.into() };
    for key in obj.keys() {
        if !defs.iter().any(|d| &d.key == key) {
            return Err(err(key, "未定義的欄位"));
        }
    }
    for d in &defs {
        match obj.get(&d.key) {
            None | Some(serde_json::Value::Null) => {
                if d.required {
                    return Err(err(&d.label, "必填"));
                }
            }
            Some(v) => {
                let ok = match d.field_type.as_str() {
                    "text" => v.is_string(),
                    "number" => v.is_number(),
                    "bool" => v.is_boolean(),
                    "date" => v.as_str().is_some_and(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
                    "select" => v.as_str().is_some_and(|s| d.options.iter().any(|o| o == s)),
                    _ => false,
                };
                if !ok {
                    return Err(err(&d.label, &format!("格式應為 {}", d.field_type)));
                }
            }
        }
    }
    Ok(())
}

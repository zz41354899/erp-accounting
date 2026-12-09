//! 分析維度：部門、專案、門市、成本中心等，由使用者自訂。

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct DimensionType {
    #[serde(default)]
    pub id: i64,
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct DimensionValue {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub type_code: String,
    pub code: String,
    pub name: String,
    #[serde(default = "yes")]
    pub is_active: bool,
}

fn yes() -> bool {
    true
}

pub async fn types(pool: &SqlitePool) -> CoreResult<Vec<DimensionType>> {
    Ok(sqlx::query_as("SELECT id, code, name FROM dimension_types ORDER BY id").fetch_all(pool).await?)
}

pub async fn values(pool: &SqlitePool, type_code: Option<&str>) -> CoreResult<Vec<DimensionValue>> {
    Ok(sqlx::query_as(
        "SELECT v.id, t.code AS type_code, v.code, v.name, v.is_active
         FROM dimension_values v JOIN dimension_types t ON t.id = v.type_id
         WHERE ?1 IS NULL OR t.code = ?1 ORDER BY t.id, v.code",
    )
    .bind(type_code)
    .fetch_all(pool)
    .await?)
}

pub async fn create_type(pool: &SqlitePool, code: &str, name: &str) -> CoreResult<DimensionType> {
    if code.trim().is_empty() || name.trim().is_empty() {
        return Err(CoreError::Invalid("維度代碼與名稱必填".into()));
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO dimension_types (code, name) VALUES (?, ?) RETURNING id")
        .bind(code.trim())
        .bind(name.trim())
        .fetch_one(pool)
        .await?;
    sqlx::query("INSERT INTO audit_log (action, entity, entity_id, detail) VALUES ('dimension.create_type', 'dimension_type', ?, json_object('code', ?))")
        .bind(id)
        .bind(code)
        .execute(pool)
        .await?;
    Ok(DimensionType { id, code: code.into(), name: name.into() })
}

pub async fn create_value(pool: &SqlitePool, type_code: &str, code: &str, name: &str) -> CoreResult<DimensionValue> {
    let type_id: i64 = sqlx::query_scalar("SELECT id FROM dimension_types WHERE code = ?")
        .bind(type_code)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::DimensionNotFound(type_code.into()))?;
    let id: i64 = sqlx::query_scalar("INSERT INTO dimension_values (type_id, code, name) VALUES (?, ?, ?) RETURNING id")
        .bind(type_id)
        .bind(code.trim())
        .bind(name.trim())
        .fetch_one(pool)
        .await?;
    sqlx::query("INSERT INTO audit_log (action, entity, entity_id, detail) VALUES ('dimension.create_value', 'dimension_value', ?, json_object('type', ?, 'code', ?))")
        .bind(id)
        .bind(type_code)
        .bind(code)
        .execute(pool)
        .await?;
    Ok(DimensionValue { id, type_code: type_code.into(), code: code.into(), name: name.into(), is_active: true })
}

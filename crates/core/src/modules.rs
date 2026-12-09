//! 產業模組的資料表 migration 執行器。模組的 SQL 依版本順序執行一次，紀錄在 module_migrations。

use sqlx::{Executor, SqlitePool};

use crate::CoreResult;

pub struct ModuleMigration {
    pub version: i64,
    pub description: &'static str,
    pub sql: &'static str,
}

pub async fn run_migrations(pool: &SqlitePool, module: &str, migrations: &[ModuleMigration]) -> CoreResult<usize> {
    let mut applied = 0;
    for m in migrations {
        let done: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM module_migrations WHERE module = ? AND version = ?")
            .bind(module)
            .bind(m.version)
            .fetch_one(pool)
            .await?;
        if done > 0 {
            continue;
        }
        let mut tx = pool.begin().await?;
        let conn: &mut sqlx::SqliteConnection = &mut tx;
        conn.execute(m.sql).await?;
        sqlx::query("INSERT INTO module_migrations (module, version) VALUES (?, ?)").bind(module).bind(m.version).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO audit_log (action, entity, detail) VALUES ('module.migrate', 'module', json_object('module', ?, 'version', ?, 'description', ?))")
            .bind(module)
            .bind(m.version)
            .bind(m.description)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        applied += 1;
    }
    Ok(applied)
}

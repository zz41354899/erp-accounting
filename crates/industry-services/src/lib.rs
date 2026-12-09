//! 服務業模組：服務項目、客戶專案、工時紀錄、依工時請款開票、專案直接成本、專案損益。
//!
//! 這個模組只用核心已公開的服務（傳票過帳、應收應付、分析維度、科目角色），
//! 完全沒有修改核心程式碼，用來證明模組介面是通用的。
//! 專案會自動建立「專案」分析維度，專案成本傳票標上維度，可在核心報表依專案篩選。

pub mod vat;
pub mod service;

use erp_module_api::{
    arg, async_trait, ChartTemplate, IndustryModule, MenuItem, ModuleContext, ModuleError, ModuleInfo, ModuleMigration, ModuleResult, Output,
};
use erp_core::chart::TemplateAccount;
use serde_json::{json, Value};

pub struct ServicesModule;

static MIGRATIONS: &[ModuleMigration] =
    &[ModuleMigration { version: 1, description: "服務項目、專案、工時、請款、專案成本", sql: include_str!("../migrations/0001_services.sql") }];

#[async_trait]
impl IndustryModule for ServicesModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            code: "services",
            name: "服務業",
            description: "顧問、設計、工程服務：專案、工時請款、專案成本與損益",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn migrations(&self) -> &'static [ModuleMigration] {
        MIGRATIONS
    }

    fn chart(&self) -> Option<ChartTemplate> {
        let acct = |code: &str, name: &str, kind: &str, parent: &str| TemplateAccount {
            code: code.into(),
            name: name.into(),
            kind: kind.into(),
            parent: Some(parent.into()),
            side: None,
        };
        Some(ChartTemplate {
            code: "services".into(),
            name: "服務業".into(),
            note: String::new(),
            accounts: vec![
                acct("4602", "顧問服務收入", "revenue", "4600"),
                acct("5602", "外包成本", "expense", "5600"),
                acct("5603", "專案材料成本", "expense", "5600"),
            ],
            roles: [("service_revenue", "4601"), ("service_cost", "5601"), ("subcontract_cost", "5602"), ("material_cost", "5603")]
                .into_iter()
                .map(|(r, c)| (r.to_string(), c.to_string()))
                .collect(),
        })
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem { path: "/m/services/projects", label: "專案與損益", icon: "briefcase" },
            MenuItem { path: "/m/services/work", label: "工時與請款", icon: "clock" },
            MenuItem { path: "/m/services/vat", label: "營業稅 401", icon: "percent" },
        ]
    }

    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output> {
        let need = |k: &str| arg(&input, k).map(str::to_string).ok_or_else(|| ModuleError::invalid(format!("缺少 {k}")));
        Ok(match command {
            "services" => service::services(ctx).await?.into(),
            "services.create" => json!({"id": service::create_service(ctx, &serde_json::from_value(input)?).await?}).into(),
            "projects" => service::projects(ctx).await?.into(),
            "projects.create" => json!({"id": service::create_project(ctx, &serde_json::from_value(input)?).await?}).into(),
            "projects.report" => service::project_report(ctx, arg(&input, "to")).await?.into(),
            "time" => service::time_entries(ctx, arg(&input, "project"), arg(&input, "unbilled") == Some("true")).await?.into(),
            "time.create" => json!({"id": service::create_time(ctx, &serde_json::from_value(input)?).await?}).into(),
            "time.delete" => {
                service::delete_time(ctx, need("id")?.parse().map_err(|_| ModuleError::invalid("id 格式錯誤"))?).await?;
                json!({"ok": true}).into()
            }
            "invoices" => service::invoices(ctx).await?.into(),
            "invoices.create" => json!({"bill_no": service::bill(ctx, &serde_json::from_value(input)?).await?}).into(),
            "costs" => service::costs(ctx).await?.into(),
            "costs.create" => json!({"entry_id": service::create_cost(ctx, &serde_json::from_value(input)?).await?}).into(),
            "vat.report" | "vat.media" => erp_module_api::vat401::command(ctx, command, &input, |f, t| vat::lines(ctx, f, t)).await?,
            other => return Err(ModuleError::unknown_command(other)),
        })
    }
}

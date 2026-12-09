//! 營建業模組：工程合約（業主、合約總價、保留款比例）與分類預算、追加減帳與預估修正、
//! 工程成本（材料、外包、人工、機具、其他；可對下包保留款）、估驗計價（扣業主保留款）、
//! 保留款收回與支付、完工比例法（成本比例）認列收入、合約資產與合約負債、虧損性合約、完工結案。

pub mod vat;
pub mod ops;
pub mod projects;
pub mod recognize;
pub mod report;
pub mod util;

use chrono::NaiveDate;
use erp_core::chart::TemplateAccount;
use erp_module_api::{
    arg, async_trait, ChartTemplate, IndustryModule, MenuItem, ModuleContext, ModuleError, ModuleInfo, ModuleMigration, ModuleResult, Output,
};
use serde_json::{json, Value};

pub struct ConstructionModule;

static MIGRATIONS: &[ModuleMigration] =
    &[ModuleMigration { version: 1, description: "工程合約、成本、估驗、保留款、收入認列", sql: include_str!("../migrations/0001_construction.sql") }];

fn date(input: &Value, key: &str) -> ModuleResult<NaiveDate> {
    let s = arg(input, key).ok_or_else(|| ModuleError::invalid(format!("缺少 {key}")))?;
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| ModuleError::invalid(format!("{key} 日期格式錯誤")))
}

fn need<'a>(input: &'a Value, key: &str) -> ModuleResult<&'a str> {
    arg(input, key).ok_or_else(|| ModuleError::invalid(format!("缺少 {key}")))
}

#[async_trait]
impl IndustryModule for ConstructionModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            code: "construction",
            name: "營建業",
            description: "營造、統包、裝修工程：工程預算、估驗計價、保留款、完工比例法",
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
            code: "construction".into(),
            name: "營建業".into(),
            note: String::new(),
            accounts: vec![
                acct("1176", "應收工程保留款", "asset", "1170"),
                acct("1180", "合約資產", "asset", "11"),
                acct("1181", "合約資產－工程", "asset", "1180"),
                acct("2133", "合約負債－工程", "liability", "2130"),
                acct("2172", "應付工程保留款", "liability", "2170"),
                acct("2250", "負債準備", "liability", "21"),
                acct("2251", "虧損性合約負債準備", "liability", "2250"),
                acct("4700", "工程收入", "revenue", "4"),
                acct("4701", "工程收入", "revenue", "4700"),
                acct("5700", "工程成本", "expense", "5"),
                acct("5701", "工程成本－材料", "expense", "5700"),
                acct("5702", "工程成本－外包", "expense", "5700"),
                acct("5703", "工程成本－人工", "expense", "5700"),
                acct("5704", "工程成本－機具設備", "expense", "5700"),
                acct("5705", "工程成本－其他", "expense", "5700"),
                acct("5709", "虧損性合約損失", "expense", "5700"),
            ],
            roles: [
                ("con_material", "5701"),
                ("con_subcontract", "5702"),
                ("con_labor", "5703"),
                ("con_equipment", "5704"),
                ("con_other", "5705"),
                ("con_loss", "5709"),
                ("con_revenue", "4701"),
                ("con_contract_asset", "1181"),
                ("con_contract_liability", "2133"),
                ("con_retention_receivable", "1176"),
                ("con_retention_payable", "2172"),
                ("con_loss_provision", "2251"),
            ]
            .into_iter()
            .map(|(r, c)| (r.to_string(), c.to_string()))
            .collect(),
        })
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem { path: "/m/construction/projects", label: "工程合約", icon: "building" },
            MenuItem { path: "/m/construction/costs", label: "工程成本", icon: "package" },
            MenuItem { path: "/m/construction/billing", label: "估驗與保留款", icon: "receipt" },
            MenuItem { path: "/m/construction/report", label: "工程損益", icon: "reports" },
            MenuItem { path: "/m/construction/vat", label: "營業稅 401", icon: "percent" },
        ]
    }

    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output> {
        use ops as o;
        Ok(match command {
            "categories" => util::CATEGORIES.iter().map(|(c, l, _)| json!({"code": c, "label": l})).collect::<Vec<_>>().into(),
            "projects" => projects::list(ctx).await?.into(),
            "projects.get" => projects::detail(ctx, need(&input, "code")?).await?.into(),
            "projects.create" => json!({"id": projects::create(ctx, &serde_json::from_value(input)?).await?}).into(),
            "projects.revise" => {
                projects::revise(ctx, &serde_json::from_value(input)?).await?;
                json!({"ok": true}).into()
            }
            "projects.complete" => recognize::complete(ctx, need(&input, "code")?, date(&input, "date")?).await?.into(),
            "costs" => o::costs(ctx, arg(&input, "project")).await?.into(),
            "costs.create" => json!({"doc_no": o::create_cost(ctx, &serde_json::from_value(input)?).await?}).into(),
            "billings" => o::billings(ctx, arg(&input, "project")).await?.into(),
            "billings.create" => json!({"bill_no": o::create_billing(ctx, &serde_json::from_value(input)?).await?}).into(),
            "retentions" => o::retentions(ctx).await?.into(),
            "retentions.release" => json!({"doc_no": o::release(ctx, &serde_json::from_value(input)?).await?}).into(),
            "recognize" => recognize::recognize(ctx, arg(&input, "project"), date(&input, "date")?).await?.into(),
            "overview" => report::overview(ctx).await?.into(),
            "vat.summary" => report::vat_summary(ctx, need(&input, "period")?).await?.into(),
            "vat.report" | "vat.media" => erp_module_api::vat401::command(ctx, command, &input, |f, t| vat::lines(ctx, f, t)).await?,
            other => return Err(ModuleError::unknown_command(other)),
        })
    }
}

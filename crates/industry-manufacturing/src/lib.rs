//! 製造業模組：料件（原料、製成品）與物料清單、原料進貨、工單（領料、報工、完工入庫）、
//! 分批成本與標準成本比較、直接人工與製造費用依工時預定分攤率分攤、銷貨與銷貨成本、盤點、營業稅彙總。

pub mod vat;
pub mod catalog;
pub mod ops;
pub mod orders;
pub mod report;
pub mod stock;

use chrono::NaiveDate;
use erp_core::chart::TemplateAccount;
use erp_module_api::{
    arg, async_trait, ChartTemplate, IndustryModule, MenuItem, ModuleContext, ModuleError, ModuleInfo, ModuleMigration, ModuleResult, Output,
};
use serde_json::{json, Value};

pub struct ManufacturingModule;

static MIGRATIONS: &[ModuleMigration] =
    &[ModuleMigration { version: 1, description: "料件、BOM、工單、進銷貨、庫存", sql: include_str!("../migrations/0001_manufacturing.sql") }];

fn date(input: &Value, key: &str) -> ModuleResult<NaiveDate> {
    let s = arg(input, key).ok_or_else(|| ModuleError::invalid(format!("缺少 {key}")))?;
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| ModuleError::invalid(format!("{key} 日期格式錯誤")))
}

fn need<'a>(input: &'a Value, key: &str) -> ModuleResult<&'a str> {
    arg(input, key).ok_or_else(|| ModuleError::invalid(format!("缺少 {key}")))
}

#[async_trait]
impl IndustryModule for ManufacturingModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            code: "manufacturing",
            name: "製造業",
            description: "加工、組裝工廠：BOM、工單領料報工、分批成本、製造費用分攤",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn migrations(&self) -> &'static [ModuleMigration] {
        MIGRATIONS
    }

    fn chart(&self) -> Option<ChartTemplate> {
        let acct = |code: &str, name: &str, parent: &str| TemplateAccount {
            code: code.into(),
            name: name.into(),
            kind: "expense".into(),
            parent: Some(parent.into()),
            side: None,
        };
        Some(ChartTemplate {
            code: "manufacturing".into(),
            name: "製造業".into(),
            note: String::new(),
            accounts: vec![
                acct("5200", "製造成本", "5"),
                acct("5201", "直接人工", "5200"),
                acct("5202", "已分攤直接人工", "5200"),
                acct("5203", "製造費用", "5200"),
                acct("5204", "已分攤製造費用", "5200"),
            ],
            roles: [
                ("mfg_material", "1331"),
                ("mfg_wip", "1321"),
                ("mfg_finished", "1311"),
                ("mfg_direct_labor", "5201"),
                ("mfg_labor_applied", "5202"),
                ("mfg_overhead", "5203"),
                ("mfg_overhead_applied", "5204"),
                ("inventory_variance", "5105"),
                ("cogs", "5101"),
                ("sales_revenue", "4101"),
            ]
            .into_iter()
            .map(|(r, c)| (r.to_string(), c.to_string()))
            .collect(),
        })
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem { path: "/m/manufacturing/orders", label: "生產工單", icon: "layers" },
            MenuItem { path: "/m/manufacturing/items", label: "料件與 BOM", icon: "package" },
            MenuItem { path: "/m/manufacturing/trade", label: "進貨與銷貨", icon: "receipt" },
            MenuItem { path: "/m/manufacturing/costs", label: "成本分析", icon: "reports" },
            MenuItem { path: "/m/manufacturing/vat", label: "營業稅 401", icon: "percent" },
        ]
    }

    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output> {
        use catalog as c;
        use ops as o;
        Ok(match command {
            "rates" => c::rates(ctx).await?.into(),
            "rates.set" => {
                c::set_rates(ctx, &serde_json::from_value(input)?).await?;
                json!({"ok": true}).into()
            }
            "items" | "products" => c::items(ctx, arg(&input, "kind")).await?.into(),
            "items.create" | "products.create" => json!({"id": c::create_item(ctx, &serde_json::from_value(input)?).await?}).into(),
            "items.update" => {
                c::update_item(ctx, &serde_json::from_value(input)?).await?;
                json!({"ok": true}).into()
            }
            "bom" => c::bom(ctx, need(&input, "product")?).await?.into(),
            "bom.set" => {
                let product = need(&input, "product")?.to_string();
                let lines: Vec<c::BomLine> = serde_json::from_value(input.get("lines").cloned().unwrap_or_default())?;
                c::set_bom(ctx, &product, &lines).await?;
                json!({"ok": true}).into()
            }
            "std-costs" => c::std_costs(ctx).await?.into(),
            "orders" => orders::list(ctx, arg(&input, "status")).await?.into(),
            "orders.get" => orders::detail(ctx, need(&input, "wo_no")?).await?.into(),
            "orders.create" => json!({"wo_no": orders::create(ctx, &serde_json::from_value(input)?).await?}).into(),
            "orders.suggest-issue" => orders::suggest_issue(ctx, need(&input, "wo_no")?).await?.into(),
            "orders.issue" => {
                let (no, cost) = orders::issue(ctx, &serde_json::from_value(input)?).await?;
                json!({"ref_no": no, "cost": cost}).into()
            }
            "orders.labor" => {
                let (no, labor, overhead) = orders::labor(ctx, &serde_json::from_value(input)?).await?;
                json!({"ref_no": no, "labor": labor, "overhead": overhead}).into()
            }
            "orders.complete" => {
                let (total, unit_cost) = orders::complete(ctx, &serde_json::from_value(input)?).await?;
                json!({"total": total, "unit_cost": unit_cost}).into()
            }
            "purchases" => o::purchases(ctx).await?.into(),
            "purchases.create" => json!({"doc_no": o::create_purchase(ctx, &serde_json::from_value(input)?).await?}).into(),
            "sales" => o::sales(ctx).await?.into(),
            "sales.create" => json!({"doc_no": o::create_sale(ctx, &serde_json::from_value(input)?).await?}).into(),
            "count.create" => {
                let (no, variance) = o::count(ctx, &serde_json::from_value(input)?).await?;
                json!({"doc_no": no, "variance": variance}).into()
            }
            "opening.stock" => {
                let lines: Vec<o::OpeningLine> = serde_json::from_value(input.get("lines").cloned().unwrap_or_default())?;
                json!({"doc_no": o::opening_stock(ctx, &lines).await?}).into()
            }
            "analysis" => report::analysis(ctx, date(&input, "from")?, date(&input, "to")?).await?.into(),
            "vat.summary" => report::vat_summary(ctx, need(&input, "period")?).await?.into(),
            "vat.report" | "vat.media" => erp_module_api::vat401::command(ctx, command, &input, |f, t| vat::lines(ctx, f, t)).await?,
            other => return Err(ModuleError::unknown_command(other)),
        })
    }
}

//! 餐飲業模組：食材與進貨（含市場無發票採購）、菜單與食譜、日結營收（含稅售價拆稅、
//! 多種付款方式）、依食譜扣料結轉食材成本、盤點盤盈虧、刷卡／行動支付／外送平台撥款、
//! 食材成本率分析與營業稅彙總。支援一般營業人（5%）與小規模營業人（不拆稅）。

pub mod catalog;
pub mod ops;
pub mod report;
pub mod stock;

use chrono::NaiveDate;
use erp_core::chart::TemplateAccount;
use erp_module_api::{
    arg, async_trait, ChartTemplate, IndustryModule, MenuItem, ModuleContext, ModuleError, ModuleInfo, ModuleMigration, ModuleResult, Output,
};
use serde_json::{json, Value};

pub struct RestaurantModule;

static MIGRATIONS: &[ModuleMigration] =
    &[ModuleMigration { version: 1, description: "食材、菜單、食譜、日結、盤點、撥款", sql: include_str!("../migrations/0001_restaurant.sql") }];

fn date(input: &Value, key: &str) -> ModuleResult<NaiveDate> {
    let s = arg(input, key).ok_or_else(|| ModuleError::invalid(format!("缺少 {key}")))?;
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| ModuleError::invalid(format!("{key} 日期格式錯誤")))
}

#[async_trait]
impl IndustryModule for RestaurantModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            code: "restaurant",
            name: "餐飲業",
            description: "餐廳、小吃、飲料店：日結營收、菜單食譜扣料、食材成本率、刷卡與外送撥款",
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
            code: "restaurant".into(),
            name: "餐飲業".into(),
            note: String::new(),
            accounts: vec![
                acct("1173", "應收信用卡款", "asset", "1170"),
                acct("1174", "應收行動支付款", "asset", "1170"),
                acct("1175", "應收外送平台款", "asset", "1170"),
                acct("4111", "餐飲收入", "revenue", "4100"),
                acct("5111", "餐飲成本（食材）", "expense", "5100"),
            ],
            roles: [
                ("food_revenue", "4111"),
                ("food_cost", "5111"),
                ("ingredient_inventory", "1331"),
                ("inventory_variance", "5105"),
                ("card_fee", "6124"),
                ("rst_card", "1173"),
                ("rst_mobile", "1174"),
                ("rst_delivery", "1175"),
            ]
            .into_iter()
            .map(|(r, c)| (r.to_string(), c.to_string()))
            .collect(),
        })
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem { path: "/m/restaurant/daily", label: "日結營收", icon: "receipt" },
            MenuItem { path: "/m/restaurant/menu", label: "菜單與食譜", icon: "journal" },
            MenuItem { path: "/m/restaurant/ingredients", label: "食材與進貨", icon: "package" },
            MenuItem { path: "/m/restaurant/analysis", label: "營業分析", icon: "reports" },
        ]
    }

    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output> {
        use catalog as c;
        use ops as o;
        Ok(match command {
            "settings" => json!({"vat_mode": erp_core::settings::get(&ctx.pool, "vat_mode").await?.unwrap_or_else(|| "general".into())}).into(),
            "settings.set" => {
                let mode = arg(&input, "vat_mode").unwrap_or("general");
                if !matches!(mode, "general" | "small") {
                    return Err(ModuleError::invalid("營業稅模式必須是 general 或 small"));
                }
                erp_core::settings::set(&ctx.pool, "vat_mode", mode).await?;
                json!({"ok": true}).into()
            }
            "ingredients" | "products" => c::ingredients(ctx).await?.into(),
            "ingredients.create" | "products.create" => json!({"id": c::create_ingredient(ctx, &serde_json::from_value(input)?).await?}).into(),
            "menu" => c::menu(ctx).await?.into(),
            "menu.create" => json!({"id": c::create_menu_item(ctx, &serde_json::from_value(input)?).await?}).into(),
            "menu.update" => {
                c::update_menu_item(ctx, &serde_json::from_value(input)?).await?;
                json!({"ok": true}).into()
            }
            "menu.costs" => c::menu_costs(ctx).await?.into(),
            "recipe" => c::recipe(ctx, arg(&input, "item").ok_or_else(|| ModuleError::invalid("缺少 item"))?).await?.into(),
            "recipe.set" => {
                let item = arg(&input, "item").ok_or_else(|| ModuleError::invalid("缺少 item"))?.to_string();
                let lines: Vec<c::RecipeLine> = serde_json::from_value(input.get("lines").cloned().unwrap_or_default())?;
                c::set_recipe(ctx, &item, &lines).await?;
                json!({"ok": true}).into()
            }
            "payment-methods" => c::payment_methods(ctx).await?.into(),
            "purchases" => o::purchases(ctx).await?.into(),
            "purchases.create" => json!({"doc_no": o::create_purchase(ctx, &serde_json::from_value(input)?).await?}).into(),
            "daily" => o::daily_sales(ctx).await?.into(),
            "daily.create" => json!({"doc_no": o::close_day(ctx, &serde_json::from_value(input)?).await?}).into(),
            "count.create" => {
                let (no, variance) = o::count(ctx, &serde_json::from_value(input)?).await?;
                json!({"doc_no": no, "variance": variance}).into()
            }
            "settlements" => o::settlements(ctx).await?.into(),
            "settlements.create" => json!({"id": o::settle(ctx, &serde_json::from_value(input)?).await?}).into(),
            "opening.stock" => {
                let lines: Vec<o::OpeningLine> = serde_json::from_value(input.get("lines").cloned().unwrap_or_default())?;
                json!({"doc_no": o::opening_stock(ctx, &lines).await?}).into()
            }
            "analysis" => report::analysis(ctx, date(&input, "from")?, date(&input, "to")?).await?.into(),
            "vat.summary" => report::vat_summary(ctx, arg(&input, "period").ok_or_else(|| ModuleError::invalid("缺少 period"))?).await?.into(),
            other => return Err(ModuleError::unknown_command(other)),
        })
    }
}

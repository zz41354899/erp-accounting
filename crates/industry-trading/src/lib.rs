//! 買賣業模組：商品、進貨、銷貨、進貨退出、銷貨退回、移動加權平均庫存、
//! 統一發票註記、營業稅 401 申報資料與媒體檔。

pub mod documents;
pub mod opening;
pub mod products;
pub mod vat;

use erp_module_api::{
    arg, async_trait, ChartTemplate, IndustryModule, MenuItem, ModuleContext, ModuleError, ModuleInfo, ModuleMigration, ModuleResult, Output,
};
use serde_json::{json, Value};

pub struct TradingModule;

static MIGRATIONS: &[ModuleMigration] = &[
    ModuleMigration { version: 1, description: "商品、進銷單據、庫存異動", sql: include_str!("../migrations/0001_trading.sql") },
    ModuleMigration { version: 2, description: "期初庫存", sql: include_str!("../migrations/0002_opening.sql") },
];

#[async_trait]
impl IndustryModule for TradingModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            code: "trading",
            name: "買賣業",
            description: "批發零售：商品進銷存、移動平均成本、統一發票與 401 申報",
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    fn migrations(&self) -> &'static [ModuleMigration] {
        MIGRATIONS
    }

    fn chart(&self) -> Option<ChartTemplate> {
        // 使用一般商業科目表既有的存貨、銷貨、銷貨成本科目，只確定角色對應。
        Some(ChartTemplate {
            code: "trading".into(),
            name: "買賣業".into(),
            note: String::new(),
            accounts: vec![],
            roles: [("inventory", "1301"), ("cogs", "5101"), ("sales_revenue", "4101"), ("sales_return", "4102")]
                .into_iter()
                .map(|(r, c)| (r.to_string(), c.to_string()))
                .collect(),
        })
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem { path: "/m/trading/documents", label: "進銷貨", icon: "receipt" },
            MenuItem { path: "/m/trading/products", label: "商品與庫存", icon: "package" },
            MenuItem { path: "/m/trading/vat", label: "營業稅 401", icon: "percent" },
        ]
    }

    async fn handle(&self, ctx: &ModuleContext, command: &str, input: Value) -> ModuleResult<Output> {
        Ok(match command {
            "products" => products::list(ctx).await?.into(),
            "products.create" => json!({"id": products::create(ctx, &serde_json::from_value(input)?).await?}).into(),
            "stock.moves" => products::moves(ctx, arg(&input, "sku").ok_or_else(|| ModuleError::invalid("缺少 sku"))?).await?.into(),
            "documents" => documents::list(ctx, arg(&input, "kind"), arg(&input, "from"), arg(&input, "to")).await?.into(),
            "documents.get" => {
                let (doc, lines) = documents::get(ctx, arg(&input, "doc_no").ok_or_else(|| ModuleError::invalid("缺少 doc_no"))?).await?;
                json!({"document": doc, "lines": lines}).into()
            }
            "opening.stock" => {
                let lines: Vec<opening::OpeningStockLine> = serde_json::from_value(input.get("lines").cloned().unwrap_or_default())?;
                json!({"doc_no": opening::create_stock(ctx, &lines).await?}).into()
            }
            "documents.create" => json!({"doc_no": documents::create(ctx, &serde_json::from_value(input)?).await?}).into(),
            "vat.report" => {
                let start = arg(&input, "period").ok_or_else(|| ModuleError::invalid("缺少 period"))?;
                let carry = input.get("carry_forward").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())).unwrap_or(0);
                vat::report(ctx, start, carry).await?.into()
            }
            "vat.media" => {
                let (filename, bytes) = vat::media_file(ctx, arg(&input, "period").ok_or_else(|| ModuleError::invalid("缺少 period"))?).await?;
                Output::File { filename, content_type: "text/plain; charset=us-ascii", bytes }
            }
            other => return Err(ModuleError::unknown_command(other)),
        })
    }
}

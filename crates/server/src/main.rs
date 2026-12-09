use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;
use erp_core::service::Ledger;
use tracing_subscriber::EnvFilter;

mod api;
mod export;
mod security;
mod spa;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    // 多帳本：資料夾裡的 active-book 指定要開啟哪一本
    let db_path = erp_core::books::active_path(&db_path()?);
    tracing::info!("資料庫：{}", db_path.display());
    if let Some(saved) = erp_core::backup::apply_pending(&db_path)? {
        println!("已換上新的帳本（或備份），原本的資料庫另存為 {}", saved.display());
    }
    let pool = erp_core::db::open(&db_path).await?;
    let ledger = Ledger::new(pool);

    let port: u16 = std::env::var("ERP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    // 只綁定 loopback，區網其他機器連不到。
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let addr = listener.local_addr()?;

    let token = security::new_token();
    let state = api::AppState::new(ledger, token.clone(), addr.port(), db_path.clone());
    // 目前啟用的產業模組：執行新版本的模組 migration
    if let Some(active) = erp_core::settings::get(state.ledger.pool(), "industry").await?.filter(|s| !s.is_empty()) {
        if let Some(m) = state.modules.iter().find(|m| m.info().code == active) {
            erp_module_api::activate(&state.ctx, m.as_ref()).await.map_err(|e| anyhow::anyhow!(e.message))?;
        }
    }
    let shutdown = state.shutdown.clone();
    let restart = state.restart.clone();
    let app = api::router(state);

    let url = format!("http://127.0.0.1:{}/?token={}", addr.port(), token);
    println!("衡帳已啟動：{url}");
    if std::env::var_os("ERP_NO_BROWSER").is_none() {
        if let Err(e) = webbrowser::open(&url) {
            tracing::warn!("無法自動開啟瀏覽器：{e}，請手動開啟上方網址");
        }
    }

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = shutdown.notified() => {}
            }
        })
        .await?;
    // 建立新帳本後自動重新啟動：用同樣的參數與環境變數再執行一次自己
    if restart.load(std::sync::atomic::Ordering::SeqCst) {
        let exe = std::env::current_exe()?;
        std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn()?;
        println!("衡帳正在重新啟動…");
    }
    Ok(())
}

fn db_path() -> anyhow::Result<PathBuf> {
    if let Some(p) = std::env::var_os("ERP_DB") {
        return Ok(PathBuf::from(p));
    }
    let dir = dirs::data_dir().context("找不到使用者資料夾，請設定 ERP_DB")?.join("erp-accounting");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("ledger.db"))
}

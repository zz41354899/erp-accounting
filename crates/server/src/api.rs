use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{middleware, Json, Router};
use erp_core::journal::JournalDraft;
use erp_core::service::Ledger;
use erp_core::CoreError;
use erp_module_api::{IndustryModule, ModuleInfo};
use serde::Deserialize;
use serde_json::json;

use crate::{security, spa};

#[derive(Clone)]
pub struct AppState {
    pub ledger: Ledger,
    pub token: String,
    pub port: u16,
    pub modules: Arc<Vec<Box<dyn IndustryModule>>>,
}

impl AppState {
    pub fn new(ledger: Ledger, token: String, port: u16) -> Self {
        let modules: Vec<Box<dyn IndustryModule>> = vec![Box::new(erp_industry_trading::TradingModule)];
        Self { ledger, token, port, modules: Arc::new(modules) }
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(|| async { Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})) }))
        .route("/api/accounts", get(accounts))
        .route("/api/periods", get(periods))
        .route("/api/periods/{period}/close", post(close_period))
        .route("/api/entries", get(entries).post(post_entry))
        .route("/api/trial-balance", get(trial_balance))
        .route("/api/modules", get(modules))
        .route("/api/modules/{module}/rules/{rule}/post", post(post_by_rule))
        .fallback(spa::serve)
        .layer(middleware::from_fn_with_state(state.clone(), security::guard))
        .with_state(state)
}

pub struct ApiError(StatusCode, String);

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> Self {
        let status = match e {
            CoreError::Db(_) | CoreError::Migrate(_) => StatusCode::INTERNAL_SERVER_ERROR,
            CoreError::PeriodClosed(_) => StatusCode::CONFLICT,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!("{e}");
        }
        ApiError(status, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

async fn accounts(State(s): State<AppState>) -> ApiResult<Vec<erp_core::service::Account>> {
    Ok(Json(s.ledger.accounts().await?))
}

async fn periods(State(s): State<AppState>) -> ApiResult<Vec<erp_core::service::Period>> {
    Ok(Json(s.ledger.periods().await?))
}

async fn close_period(State(s): State<AppState>, Path(period): Path<String>) -> ApiResult<serde_json::Value> {
    s.ledger.close_period(&period).await?;
    Ok(Json(json!({"period": period, "status": "closed"})))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}

async fn entries(State(s): State<AppState>, Query(q): Query<Limit>) -> ApiResult<Vec<erp_core::service::EntrySummary>> {
    Ok(Json(s.ledger.recent_entries(q.limit.unwrap_or(50).clamp(1, 500)).await?))
}

async fn post_entry(State(s): State<AppState>, Json(draft): Json<JournalDraft>) -> ApiResult<erp_core::service::PostedEntry> {
    Ok(Json(s.ledger.post(&draft).await?))
}

#[derive(Deserialize)]
struct TbQuery {
    period: String,
}

async fn trial_balance(State(s): State<AppState>, Query(q): Query<TbQuery>) -> ApiResult<Vec<erp_core::service::TrialBalanceRow>> {
    Ok(Json(s.ledger.trial_balance(&q.period).await?))
}

async fn modules(State(s): State<AppState>) -> Json<Vec<ModuleInfo>> {
    Json(s.modules.iter().map(|m| m.info()).collect())
}

async fn post_by_rule(
    State(s): State<AppState>,
    Path((module, rule)): Path<(String, String)>,
    Json(doc): Json<serde_json::Value>,
) -> ApiResult<erp_core::service::PostedEntry> {
    let not_found = || ApiError(StatusCode::NOT_FOUND, format!("找不到過帳規則 {module}:{rule}"));
    let m = s.modules.iter().find(|m| m.info().code == module).ok_or_else(not_found)?;
    let full = format!("{module}:{rule}");
    let r = m.posting_rules().into_iter().find(|r| r.code() == full).ok_or_else(not_found)?;
    let draft = r.to_journal(&doc).map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    Ok(Json(s.ledger.post(&draft).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::ServiceExt;

    async fn app() -> Router {
        let ledger = Ledger::new(erp_core::db::open_in_memory().await.unwrap());
        router(AppState::new(ledger, "secret".into(), 4000))
    }

    fn req(uri: &str, host: &str, auth: Option<&str>) -> Request<Body> {
        let mut b = Request::get(uri).header(header::HOST, host);
        if let Some(t) = auth {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        b.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn rejects_bad_host() {
        let res = app().await.oneshot(req("/api/health", "evil.example:4000", Some("secret"))).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn rejects_missing_token() {
        let res = app().await.oneshot(req("/api/health", "127.0.0.1:4000", None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        let res = app().await.oneshot(req("/api/health", "127.0.0.1:4000", Some("wrong"))).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn token_query_sets_cookie() {
        let res = app().await.oneshot(req("/?token=secret", "localhost:4000", None)).await.unwrap();
        assert!(res.status().is_redirection());
        let cookie = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    }

    #[tokio::test]
    async fn accepts_valid_request() {
        let res = app().await.oneshot(req("/api/accounts", "127.0.0.1:4000", Some("secret"))).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}

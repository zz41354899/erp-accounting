use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{middleware, Json, Router};
use chrono::NaiveDate;
use erp_core::arap::{self, ArAp, Counterparty, DocKind, NewDocument, NewSettlement};
use erp_core::chart::{self, AccountUpdate, NewAccount};
use erp_core::custom_fields::{self, FieldDef};
use erp_core::journal::JournalDraft;
use erp_core::service::{EntryFilter, Ledger};
use erp_core::{dimensions, settings, CoreError};
use erp_module_api::{IndustryModule, ModuleInfo};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{security, spa};

#[derive(Clone)]
pub struct AppState {
    pub ledger: Ledger,
    pub arap: ArAp,
    pub token: String,
    pub port: u16,
    pub modules: Arc<Vec<Box<dyn IndustryModule>>>,
}

impl AppState {
    pub fn new(ledger: Ledger, token: String, port: u16) -> Self {
        let modules: Vec<Box<dyn IndustryModule>> = vec![Box::new(erp_industry_trading::TradingModule)];
        let arap = ArAp::new(ledger.pool().clone());
        Self { ledger, arap, token, port, modules: Arc::new(modules) }
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(|| async { Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})) }))
        .route("/api/company", get(company).put(set_company))
        .route("/api/accounts", get(accounts).post(create_account))
        .route("/api/accounts/{code}", patch(update_account))
        .route("/api/account-roles", get(roles))
        .route("/api/account-roles/{role}", put(set_role))
        .route("/api/periods", get(periods))
        .route("/api/periods/{period}/close", post(close_period))
        .route("/api/entries", get(entries).post(post_entry))
        .route("/api/entries/drafts", post(save_draft))
        .route("/api/entries/{id}", get(entry).put(update_draft).delete(delete_draft))
        .route("/api/entries/{id}/post", post(post_draft))
        .route("/api/entries/{id}/reverse", post(reverse))
        .route("/api/trial-balance", get(trial_balance))
        .route("/api/dimensions", get(dim_types).post(create_dim_type))
        .route("/api/dimensions/{type}/values", get(dim_values).post(create_dim_value))
        .route("/api/custom-fields", get(list_fields).post(create_field))
        .route("/api/audit-log", get(audit_log))
        .route("/api/counterparties", get(counterparties).post(create_counterparty))
        .route("/api/documents", get(documents).post(create_document))
        .route("/api/documents/{doc_no}/settle", post(settle))
        .route("/api/aging", get(aging))
        .route("/api/modules", get(modules))
        .route("/api/modules/{module}/rules/{rule}/post", post(post_by_rule))
        .fallback(spa::serve)
        .layer(middleware::from_fn_with_state(state.clone(), security::guard))
        .with_state(state)
}

pub struct ApiError(StatusCode, String);

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> Self {
        let status = match &e {
            CoreError::Db(sqlx::Error::Database(_)) => StatusCode::CONFLICT,
            CoreError::Db(_) | CoreError::Migrate(_) => StatusCode::INTERNAL_SERVER_ERROR,
            CoreError::PeriodClosed(_) | CoreError::EntryPosted(_) | CoreError::AlreadyReversed(_) => StatusCode::CONFLICT,
            CoreError::EntryNotFound(_) | CoreError::DocumentNotFound(_) => StatusCode::NOT_FOUND,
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

fn ok() -> ApiResult<Value> {
    Ok(Json(json!({"ok": true})))
}

// ---------- 公司 ----------

async fn company(State(s): State<AppState>) -> ApiResult<Value> {
    let p = s.ledger.pool();
    Ok(Json(json!({
        "name": settings::get(p, "company_name").await?.unwrap_or_default(),
        "tax_id": settings::get(p, "company_tax_id").await?.unwrap_or_default(),
        "industry": settings::get(p, "industry").await?.unwrap_or_default(),
    })))
}

#[derive(Deserialize)]
struct CompanyIn {
    name: String,
    tax_id: String,
}

async fn set_company(State(s): State<AppState>, Json(c): Json<CompanyIn>) -> ApiResult<Value> {
    settings::set(s.ledger.pool(), "company_name", c.name.trim()).await?;
    settings::set(s.ledger.pool(), "company_tax_id", c.tax_id.trim()).await?;
    ok()
}

// ---------- 科目 ----------

#[derive(Deserialize)]
struct AllQuery {
    all: Option<bool>,
}

async fn accounts(State(s): State<AppState>, Query(q): Query<AllQuery>) -> ApiResult<Vec<chart::Account>> {
    Ok(Json(chart::accounts(s.ledger.pool(), q.all.unwrap_or(false)).await?))
}

async fn create_account(State(s): State<AppState>, Json(a): Json<NewAccount>) -> ApiResult<chart::Account> {
    Ok(Json(chart::create_account(s.ledger.pool(), &a).await?))
}

async fn update_account(State(s): State<AppState>, Path(code): Path<String>, Json(u): Json<AccountUpdate>) -> ApiResult<Value> {
    chart::update_account(s.ledger.pool(), &code, &u).await?;
    ok()
}

async fn roles(State(s): State<AppState>) -> ApiResult<std::collections::BTreeMap<String, String>> {
    Ok(Json(chart::roles(s.ledger.pool()).await?))
}

#[derive(Deserialize)]
struct RoleIn {
    code: String,
}

async fn set_role(State(s): State<AppState>, Path(role): Path<String>, Json(r): Json<RoleIn>) -> ApiResult<Value> {
    chart::set_role(s.ledger.pool(), &role, &r.code).await?;
    ok()
}

// ---------- 期間 ----------

async fn periods(State(s): State<AppState>) -> ApiResult<Vec<erp_core::service::Period>> {
    Ok(Json(s.ledger.periods().await?))
}

async fn close_period(State(s): State<AppState>, Path(period): Path<String>) -> ApiResult<Value> {
    s.ledger.close_period(&period).await?;
    Ok(Json(json!({"period": period, "status": "closed"})))
}

// ---------- 傳票 ----------

async fn entries(State(s): State<AppState>, Query(f): Query<EntryFilter>) -> ApiResult<Vec<erp_core::service::EntrySummary>> {
    Ok(Json(s.ledger.entries(&f).await?))
}

async fn entry(State(s): State<AppState>, Path(id): Path<i64>) -> ApiResult<erp_core::service::EntryDetail> {
    Ok(Json(s.ledger.entry(id).await?))
}

async fn post_entry(State(s): State<AppState>, Json(draft): Json<JournalDraft>) -> ApiResult<erp_core::service::PostedEntry> {
    Ok(Json(s.ledger.post(&draft).await?))
}

async fn save_draft(State(s): State<AppState>, Json(draft): Json<JournalDraft>) -> ApiResult<Value> {
    let id = s.ledger.save_draft(&draft).await?;
    Ok(Json(json!({"id": id})))
}

async fn update_draft(State(s): State<AppState>, Path(id): Path<i64>, Json(draft): Json<JournalDraft>) -> ApiResult<Value> {
    s.ledger.update_draft(id, &draft).await?;
    ok()
}

async fn delete_draft(State(s): State<AppState>, Path(id): Path<i64>) -> ApiResult<Value> {
    s.ledger.delete_draft(id).await?;
    ok()
}

async fn post_draft(State(s): State<AppState>, Path(id): Path<i64>) -> ApiResult<erp_core::service::PostedEntry> {
    Ok(Json(s.ledger.post_draft(id).await?))
}

#[derive(Deserialize)]
struct ReverseIn {
    date: NaiveDate,
    description: Option<String>,
}

async fn reverse(State(s): State<AppState>, Path(id): Path<i64>, Json(r): Json<ReverseIn>) -> ApiResult<erp_core::service::PostedEntry> {
    Ok(Json(s.ledger.reverse(id, r.date, r.description.filter(|d| !d.trim().is_empty())).await?))
}

#[derive(Deserialize)]
struct TbQuery {
    period: String,
}

async fn trial_balance(State(s): State<AppState>, Query(q): Query<TbQuery>) -> ApiResult<Vec<erp_core::service::TrialBalanceRow>> {
    Ok(Json(s.ledger.trial_balance(&q.period).await?))
}

// ---------- 維度與自訂欄位 ----------

#[derive(Deserialize)]
struct CodeName {
    code: String,
    name: String,
}

async fn dim_types(State(s): State<AppState>) -> ApiResult<Vec<dimensions::DimensionType>> {
    Ok(Json(dimensions::types(s.ledger.pool()).await?))
}

async fn create_dim_type(State(s): State<AppState>, Json(c): Json<CodeName>) -> ApiResult<dimensions::DimensionType> {
    Ok(Json(dimensions::create_type(s.ledger.pool(), &c.code, &c.name).await?))
}

async fn dim_values(State(s): State<AppState>, Path(ty): Path<String>) -> ApiResult<Vec<dimensions::DimensionValue>> {
    let ty = (ty != "_all").then_some(ty);
    Ok(Json(dimensions::values(s.ledger.pool(), ty.as_deref()).await?))
}

async fn create_dim_value(State(s): State<AppState>, Path(ty): Path<String>, Json(c): Json<CodeName>) -> ApiResult<dimensions::DimensionValue> {
    Ok(Json(dimensions::create_value(s.ledger.pool(), &ty, &c.code, &c.name).await?))
}

async fn list_fields(State(s): State<AppState>) -> ApiResult<Vec<FieldDef>> {
    Ok(Json(custom_fields::list(s.ledger.pool(), None).await?))
}

async fn create_field(State(s): State<AppState>, Json(f): Json<FieldDef>) -> ApiResult<FieldDef> {
    Ok(Json(custom_fields::create(s.ledger.pool(), &f).await?))
}

#[derive(Deserialize)]
struct AuditQuery {
    limit: Option<i64>,
}

async fn audit_log(State(s): State<AppState>, Query(q): Query<AuditQuery>) -> ApiResult<Vec<Value>> {
    let rows: Vec<(i64, String, String, Option<String>, Option<i64>, String)> =
        sqlx::query_as("SELECT id, at, action, entity, entity_id, detail FROM audit_log ORDER BY id DESC LIMIT ?")
            .bind(q.limit.unwrap_or(200).clamp(1, 2000))
            .fetch_all(s.ledger.pool())
            .await
            .map_err(CoreError::from)?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, at, action, entity, entity_id, detail)| {
                json!({"id": id, "at": at, "action": action, "entity": entity, "entity_id": entity_id,
                       "detail": serde_json::from_str::<Value>(&detail).unwrap_or(Value::Null)})
            })
            .collect(),
    ))
}

// ---------- 應收應付 ----------

async fn counterparties(State(s): State<AppState>) -> ApiResult<Vec<Counterparty>> {
    Ok(Json(s.arap.counterparties().await?))
}

async fn create_counterparty(State(s): State<AppState>, Json(c): Json<Counterparty>) -> ApiResult<Counterparty> {
    Ok(Json(s.arap.create_counterparty(&c).await?))
}

#[derive(Deserialize)]
struct DocQuery {
    kind: DocKind,
    open: Option<bool>,
}

async fn documents(State(s): State<AppState>, Query(q): Query<DocQuery>) -> ApiResult<Vec<arap::DocumentView>> {
    Ok(Json(s.arap.documents(q.kind, q.open.unwrap_or(false)).await?))
}

async fn create_document(State(s): State<AppState>, Json(d): Json<NewDocument>) -> ApiResult<arap::DocumentView> {
    Ok(Json(s.arap.create_document(&d).await?))
}

#[derive(Deserialize)]
struct SettleIn {
    settle_date: NaiveDate,
    amount: erp_core::Money,
    cash_account_code: String,
}

async fn settle(State(s): State<AppState>, Path(doc_no): Path<String>, Json(i): Json<SettleIn>) -> ApiResult<arap::DocumentView> {
    Ok(Json(
        s.arap
            .settle(&NewSettlement { doc_no, settle_date: i.settle_date, amount: i.amount, cash_account_code: i.cash_account_code })
            .await?,
    ))
}

#[derive(Deserialize)]
struct AgingQuery {
    kind: DocKind,
    as_of: NaiveDate,
}

async fn aging(State(s): State<AppState>, Query(q): Query<AgingQuery>) -> ApiResult<Vec<arap::AgingRow>> {
    Ok(Json(s.arap.aging(q.kind, q.as_of).await?))
}

// ---------- 模組 ----------

async fn modules(State(s): State<AppState>) -> Json<Vec<ModuleInfo>> {
    Json(s.modules.iter().map(|m| m.info()).collect())
}

async fn post_by_rule(
    State(s): State<AppState>,
    Path((module, rule)): Path<(String, String)>,
    Json(doc): Json<Value>,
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

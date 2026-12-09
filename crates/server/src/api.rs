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
use erp_module_api::{ErrorKind, IndustryModule, ModuleContext, ModuleError, Output};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{export, security, spa};
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::http::header;
use erp_core::reports::{self, DimFilter};
use std::path::PathBuf;

#[derive(Clone)]
pub struct AppState {
    pub ledger: Ledger,
    pub arap: ArAp,
    pub token: String,
    pub port: u16,
    pub db_path: PathBuf,
    pub ctx: ModuleContext,
    pub modules: Arc<Vec<Arc<dyn IndustryModule>>>,
    /// 通知伺服器結束（建立新帳本後重新啟動）
    pub shutdown: Arc<tokio::sync::Notify>,
    pub restart: Arc<std::sync::atomic::AtomicBool>,
}

impl AppState {
    pub fn new(ledger: Ledger, token: String, port: u16, db_path: PathBuf) -> Self {
        let modules: Vec<Arc<dyn IndustryModule>> = vec![Arc::new(erp_industry_trading::TradingModule), Arc::new(erp_industry_services::ServicesModule), Arc::new(erp_industry_restaurant::RestaurantModule), Arc::new(erp_industry_manufacturing::ManufacturingModule), Arc::new(erp_industry_construction::ConstructionModule)];
        let arap = ArAp::new(ledger.pool().clone());
        let ctx = ModuleContext::new(ledger.pool().clone());
        Self { ledger, arap, token, port, db_path, ctx, modules: Arc::new(modules), shutdown: Default::default(), restart: Default::default() }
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
        .route("/api/reports/trial-balance", get(rpt_trial_balance))
        .route("/api/reports/general-ledger", get(rpt_general_ledger))
        .route("/api/reports/subsidiary-ledger", get(rpt_subsidiary_ledger))
        .route("/api/reports/balance-sheet", get(rpt_balance_sheet))
        .route("/api/reports/income-statement", get(rpt_income_statement))
        .route("/api/years/{year}/close", post(close_year))
        .route("/api/backup", get(backup))
        .route("/api/restore", post(restore).layer(DefaultBodyLimit::max(1024 * 1024 * 1024)))
        .route("/api/sample/load", post(load_sample))
        .route("/api/books", get(books))
        .route("/api/books/new", post(new_book))
        .route("/api/books/switch", post(switch_book))
        .route("/api/books/delete", post(delete_book))
        .route("/api/opening", get(opening_status))
        .route("/api/opening/cutoff", post(opening_cutoff))
        .route("/api/opening/items", get(opening_items).post(opening_add_item))
        .route("/api/opening/balances", get(opening_balances))
        .route("/api/opening/finalize", post(opening_finalize))
        .route("/api/import/parse", post(import_parse).layer(DefaultBodyLimit::max(50 * 1024 * 1024)))
        .route("/api/dimensions", get(dim_types).post(create_dim_type))
        .route("/api/dimensions/{type}/values", get(dim_values).post(create_dim_value))
        .route("/api/custom-fields", get(list_fields).post(create_field))
        .route("/api/audit-log", get(audit_log))
        .route("/api/counterparties", get(counterparties).post(create_counterparty))
        .route("/api/documents", get(documents).post(create_document))
        .route("/api/documents/{doc_no}/settle", post(settle))
        .route("/api/aging", get(aging))
        .route("/api/modules", get(modules))
        .route("/api/modules/{module}/activate", post(activate_module))
        .route("/api/m/{module}/{command}", get(module_query).post(module_command))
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
        "tax_registration_no": settings::get(p, "tax_registration_no").await?.unwrap_or_default(),
    })))
}

#[derive(Deserialize)]
struct CompanyIn {
    name: String,
    tax_id: String,
    #[serde(default)]
    tax_registration_no: String,
}

async fn set_company(State(s): State<AppState>, Json(c): Json<CompanyIn>) -> ApiResult<Value> {
    settings::set(s.ledger.pool(), "company_name", c.name.trim()).await?;
    let tax_id = c.tax_id.trim();
    if !tax_id.is_empty() && !arap::valid_tax_id(tax_id) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "統一編號格式或檢查碼不正確".into()));
    }
    let reg = c.tax_registration_no.trim();
    if !reg.is_empty() && (reg.len() != 9 || !reg.bytes().all(|b| b.is_ascii_digit())) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "稅籍編號應為 9 位數字".into()));
    }
    settings::set(s.ledger.pool(), "company_tax_id", tax_id).await?;
    settings::set(s.ledger.pool(), "tax_registration_no", reg).await?;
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

// ---------- 報表 ----------

#[derive(Deserialize)]
struct RptQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    as_of: Option<NaiveDate>,
    account: Option<String>,
    dim: Option<String>,
    format: Option<String>,
}

impl RptQuery {
    fn range(&self) -> Result<(NaiveDate, NaiveDate), ApiError> {
        match (self.from, self.to) {
            (Some(f), Some(t)) if f <= t => Ok((f, t)),
            _ => Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "請提供正確的起訖日期 from、to".into())),
        }
    }
    fn dim(&self) -> Result<Option<DimFilter>, ApiError> {
        Ok(DimFilter::parse(self.dim.as_deref().unwrap_or(""))?)
    }
    fn export(&self) -> Option<&str> {
        self.format.as_deref().filter(|f| *f == "csv" || *f == "xlsx")
    }
}

async fn company_name(s: &AppState) -> String {
    settings::get(s.ledger.pool(), "company_name").await.ok().flatten().unwrap_or_default()
}

async fn rpt_trial_balance(State(s): State<AppState>, Query(q): Query<RptQuery>) -> Result<Response, ApiError> {
    let (from, to) = q.range()?;
    let tb = reports::trial_balance(s.ledger.pool(), from, to, &q.dim()?).await?;
    Ok(match q.export() {
        Some(f) => export::trial_balance(&tb, &company_name(&s).await, &q.dim).respond(f, &format!("試算表_{from}_{to}")),
        None => Json(tb).into_response(),
    })
}

async fn rpt_general_ledger(State(s): State<AppState>, Query(q): Query<RptQuery>) -> Result<Response, ApiError> {
    let (from, to) = q.range()?;
    let account = q.account.as_deref().filter(|a| !a.is_empty());
    let gl = reports::general_ledger(s.ledger.pool(), from, to, account, &q.dim()?).await?;
    Ok(match q.export() {
        Some(f) => export::general_ledger(&gl, &company_name(&s).await, &from.to_string(), &to.to_string(), &q.dim)
            .respond(f, &format!("總分類帳_{from}_{to}")),
        None => Json(gl).into_response(),
    })
}

async fn rpt_subsidiary_ledger(State(s): State<AppState>, Query(q): Query<RptQuery>) -> Result<Response, ApiError> {
    let (from, to) = q.range()?;
    let account = q.account.clone().ok_or_else(|| ApiError(StatusCode::UNPROCESSABLE_ENTITY, "請選擇科目".into()))?;
    let sl = reports::subsidiary_ledger(s.ledger.pool(), &account, from, to, &q.dim()?).await?;
    Ok(match q.export() {
        Some(f) => export::subsidiary_ledger(&sl, &company_name(&s).await, &from.to_string(), &to.to_string(), &q.dim)
            .respond(f, &format!("明細分類帳_{account}_{from}_{to}")),
        None => Json(sl).into_response(),
    })
}

async fn rpt_balance_sheet(State(s): State<AppState>, Query(q): Query<RptQuery>) -> Result<Response, ApiError> {
    let as_of = q.as_of.or(q.to).ok_or_else(|| ApiError(StatusCode::UNPROCESSABLE_ENTITY, "請提供 as_of 日期".into()))?;
    let bs = reports::balance_sheet(s.ledger.pool(), as_of).await?;
    Ok(match q.export() {
        Some(f) => export::balance_sheet(&bs, &company_name(&s).await).respond(f, &format!("資產負債表_{as_of}")),
        None => Json(bs).into_response(),
    })
}

async fn rpt_income_statement(State(s): State<AppState>, Query(q): Query<RptQuery>) -> Result<Response, ApiError> {
    let (from, to) = q.range()?;
    let is = reports::income_statement(s.ledger.pool(), from, to, &q.dim()?).await?;
    Ok(match q.export() {
        Some(f) => export::income_statement(&is, &company_name(&s).await, &q.dim).respond(f, &format!("損益表_{from}_{to}")),
        None => Json(is).into_response(),
    })
}

async fn close_year(State(s): State<AppState>, Path(year): Path<i32>) -> ApiResult<Vec<erp_core::service::PostedEntry>> {
    Ok(Json(s.ledger.close_year(year).await?))
}

// ---------- 備份還原 ----------

async fn backup(State(s): State<AppState>) -> Result<Response, ApiError> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let tmp = std::env::temp_dir().join(format!("erp-backup-{}-{stamp}.db", std::process::id()));
    erp_core::backup::backup_to(s.ledger.pool(), &tmp).await?;
    let bytes = std::fs::read(&tmp).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let _ = std::fs::remove_file(&tmp);
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"erp-backup-{stamp}.db\"")),
        ],
        bytes,
    )
        .into_response())
}

async fn restore(State(s): State<AppState>, body: Bytes) -> ApiResult<Value> {
    let n = erp_core::backup::stage_restore(&s.db_path, &body).await?;
    Ok(Json(json!({"entries": n, "message": "備份檔驗證通過，請關閉並重新啟動程式，還原才會生效。目前的資料會另存一份。"})))
}

async fn load_sample(State(s): State<AppState>) -> ApiResult<Value> {
    let n = erp_core::sample::load_sample_2025(s.ledger.pool()).await?;
    Ok(Json(json!({"entries": n})))
}

// ---------- 新帳本與開帳 ----------

#[derive(Deserialize)]
struct ConfirmIn {
    confirm: String,
    #[serde(default)]
    company_name: String,
}

fn restart_soon(s: &AppState) {
    s.restart.store(true, std::sync::atomic::Ordering::SeqCst);
    let notify = s.shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        notify.notify_one();
    });
}

async fn books(State(s): State<AppState>) -> ApiResult<Vec<erp_core::books::BookInfo>> {
    Ok(Json(erp_core::books::list(&s.db_path, &s.db_path).await?))
}

/// 建立全新的空白帳本並切換過去。目前的帳本原封不動，之後可以從帳本清單切換回來。
async fn new_book(State(s): State<AppState>, Json(c): Json<ConfirmIn>) -> ApiResult<Value> {
    if c.confirm != "建立新帳本" {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "請輸入「建立新帳本」確認".into()));
    }
    let file = erp_core::books::create(&s.db_path, &c.company_name).await?;
    restart_soon(&s);
    Ok(Json(json!({"file": file, "message": "已建立新帳本，衡帳正在重新啟動，新視窗會自動開啟。原本的帳本還在，可以從帳本清單切換回去。"})))
}

#[derive(Deserialize)]
struct SwitchIn {
    file: String,
}

/// 切換到同一資料夾裡的另一本帳，伺服器重新啟動後開啟。
async fn switch_book(State(s): State<AppState>, Json(b): Json<SwitchIn>) -> ApiResult<Value> {
    if s.db_path.file_name().map(|f| f.to_string_lossy() == b.file.as_str()).unwrap_or(false) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "已經是目前的帳本".into()));
    }
    erp_core::books::switch_to(&s.db_path, &b.file).await?;
    restart_soon(&s);
    Ok(Json(json!({"message": "正在切換帳本，衡帳會重新啟動並開啟新視窗。"})))
}

#[derive(Deserialize)]
struct DeleteBookIn {
    file: String,
    confirm: String,
}

/// 刪除不在使用中的帳本：檔案搬到資料夾裡的 deleted-books，不會真的刪掉。
async fn delete_book(State(s): State<AppState>, Json(b): Json<DeleteBookIn>) -> ApiResult<Value> {
    let dest = erp_core::books::remove(&s.db_path, &b.file, &b.confirm).await?;
    Ok(Json(json!({"moved_to": dest.display().to_string(), "message": format!("帳本已移到 {}，需要時可以把檔案搬回原資料夾復原。", dest.display())})))
}

async fn opening_status(State(s): State<AppState>) -> ApiResult<erp_core::opening::OpeningStatus> {
    Ok(Json(erp_core::opening::status(s.ledger.pool()).await?))
}

#[derive(Deserialize)]
struct CutoffIn {
    date: NaiveDate,
}

async fn opening_cutoff(State(s): State<AppState>, Json(c): Json<CutoffIn>) -> ApiResult<Value> {
    erp_core::opening::set_cutoff(s.ledger.pool(), c.date).await?;
    ok()
}

async fn opening_items(State(s): State<AppState>) -> ApiResult<Vec<erp_core::opening::OpenItem>> {
    Ok(Json(erp_core::opening::items(s.ledger.pool()).await?))
}

async fn opening_add_item(State(s): State<AppState>, Json(i): Json<erp_core::opening::NewOpenItem>) -> ApiResult<Value> {
    Ok(Json(json!({"doc_no": erp_core::opening::add_item(s.ledger.pool(), &i).await?})))
}

async fn opening_balances(State(s): State<AppState>) -> ApiResult<Vec<erp_core::opening::BalanceRow>> {
    Ok(Json(erp_core::opening::balance_rows(s.ledger.pool()).await?))
}

#[derive(Deserialize)]
struct FinalizeIn {
    lines: Vec<erp_core::opening::OpeningBalance>,
}

async fn opening_finalize(State(s): State<AppState>, Json(f): Json<FinalizeIn>) -> ApiResult<Value> {
    Ok(Json(json!({"entry_no": erp_core::opening::finalize(s.ledger.pool(), &f.lines).await?})))
}

#[derive(Deserialize)]
struct ParseQuery {
    name: String,
}

/// 把上傳的 Excel（xlsx、xls、ods）或 CSV 讀成文字表格，第一列為標題。CSV 支援 UTF-8 與 Big5。
async fn import_parse(Query(q): Query<ParseQuery>, body: Bytes) -> ApiResult<Value> {
    let bad = |m: String| ApiError(StatusCode::UNPROCESSABLE_ENTITY, m);
    let lower = q.name.to_lowercase();
    let mut rows: Vec<Vec<String>> = Vec::new();
    if lower.ends_with(".csv") || lower.ends_with(".txt") {
        let text = match std::str::from_utf8(&body) {
            Ok(t) => t.trim_start_matches('\u{feff}').to_string(),
            Err(_) => encoding_rs::BIG5.decode(&body).0.into_owned(),
        };
        let mut rdr = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(text.as_bytes());
        for r in rdr.records() {
            let r = r.map_err(|e| bad(format!("CSV 格式錯誤：{e}")))?;
            rows.push(r.iter().map(|c| c.trim().to_string()).collect());
        }
    } else {
        use calamine::{Data, Reader};
        let mut wb = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(body.to_vec()))
            .map_err(|e| bad(format!("無法讀取 Excel 檔：{e}")))?;
        let sheet = wb.sheet_names().first().cloned().ok_or_else(|| bad("Excel 檔沒有工作表".into()))?;
        let range = wb.worksheet_range(&sheet).map_err(|e| bad(format!("無法讀取工作表：{e}")))?;
        for r in range.rows() {
            rows.push(
                r.iter()
                    .map(|c| match c {
                        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
                        Data::DateTime(d) => NaiveDate::from_ymd_opt(1899, 12, 30)
                            .and_then(|b| b.checked_add_days(chrono::Days::new(d.as_f64().floor() as u64)))
                            .map(|x| x.to_string())
                            .unwrap_or_else(|| c.to_string()),
                        other => other.to_string().trim().to_string(),
                    })
                    .collect(),
            );
        }
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    if rows.is_empty() {
        return Err(bad("檔案是空的".into()));
    }
    let headers = rows.remove(0);
    Ok(Json(json!({"headers": headers, "rows": rows})))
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

impl From<ModuleError> for ApiError {
    fn from(e: ModuleError) -> Self {
        let status = match e.kind {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError(status, e.message)
    }
}

async fn modules(State(s): State<AppState>) -> ApiResult<Vec<Value>> {
    let active = settings::get(s.ledger.pool(), "industry").await?.unwrap_or_default();
    Ok(Json(
        s.modules
            .iter()
            .map(|m| json!({"info": m.info(), "menu": m.menu(), "active": m.info().code == active}))
            .collect(),
    ))
}

fn find_module(s: &AppState, code: &str) -> Result<Arc<dyn IndustryModule>, ApiError> {
    s.modules
        .iter()
        .find(|m| m.info().code == code)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("找不到模組 {code}")))
}

async fn activate_module(State(s): State<AppState>, Path(code): Path<String>) -> ApiResult<Value> {
    let m = find_module(&s, &code)?;
    erp_module_api::activate(&s.ctx, m.as_ref()).await?;
    ok()
}

fn module_response(out: Output) -> Response {
    match out {
        Output::Json(v) => Json(v).into_response(),
        Output::File { filename, content_type, bytes } => (
            [
                (header::CONTENT_TYPE, content_type.to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
            ],
            bytes,
        )
            .into_response(),
    }
}

async fn run_module(s: &AppState, module: &str, command: &str, input: Value) -> Result<Response, ApiError> {
    let active = settings::get(s.ledger.pool(), "industry").await?.unwrap_or_default();
    if active != module {
        return Err(ApiError(StatusCode::CONFLICT, format!("目前未啟用模組 {module}")));
    }
    let m = find_module(s, module)?;
    Ok(module_response(m.handle(&s.ctx, command, input).await?))
}

async fn module_query(
    State(s): State<AppState>,
    Path((module, command)): Path<(String, String)>,
    Query(q): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Response, ApiError> {
    let input = Value::Object(q.into_iter().map(|(k, v)| (k, Value::String(v))).collect());
    run_module(&s, &module, &command, input).await
}

async fn module_command(
    State(s): State<AppState>,
    Path((module, command)): Path<(String, String)>,
    Json(input): Json<Value>,
) -> Result<Response, ApiError> {
    run_module(&s, &module, &command, input).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::ServiceExt;

    async fn app() -> Router {
        let ledger = Ledger::new(erp_core::db::open_in_memory().await.unwrap());
        router(AppState::new(ledger, "secret".into(), 4000, std::env::temp_dir().join("erp-test.db")))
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

/// 編譯期檢查：模組啟用流程的 future 必須是 Send，才能放進 axum handler。
#[allow(dead_code)]
fn _send_check(s: AppState, m: Arc<dyn IndustryModule>) {
    fn is_send<T: Send>(_: T) {}
    is_send(async move { erp_module_api::activate(&s.ctx, m.as_ref()).await });
}

use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/.output/public"]
struct Assets;

/// 回傳內嵌的 Nuxt 靜態檔；找不到的路徑回 index.html（SPA 路由）。
pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(file) = Assets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref().to_string())], file.data).into_response();
    }
    match Assets::get("index.html") {
        Some(file) => ([(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())], file.data).into_response(),
        None => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            "<h1>前端尚未建置</h1><p>請先在 web/ 執行 <code>pnpm generate</code>，再重新編譯。API 可在 /api/health 測試。</p>",
        )
            .into_response(),
    }
}

//! 本機安全：一次性 token 與 Host 標頭檢查。
//!
//! - 每次啟動產生新的隨機 token，只出現在自動開啟的網址裡。
//! - 瀏覽器帶 `?token=` 進來時換成 HttpOnly + SameSite=Strict cookie，再導回乾淨網址。
//! - 所有請求都要 Host 為 127.0.0.1:PORT 或 localhost:PORT，擋 DNS rebinding。
//! - /api 需要 cookie 或 `Authorization: Bearer <token>`。

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use rand::RngCore;

use crate::api::AppState;

pub const COOKIE_NAME: &str = "erp_session";

pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn host_ok(req: &Request, port: u16) -> bool {
    let Some(host) = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn cookie_token(req: &Request) -> Option<&str> {
    req.headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE_NAME)
        .map(|(_, v)| v)
}

fn bearer_token(req: &Request) -> Option<&str> {
    req.headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

fn query_token(req: &Request) -> Option<&str> {
    req.uri().query()?.split('&').find_map(|kv| kv.strip_prefix("token="))
}

pub async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !host_ok(&req, state.port) {
        return (StatusCode::FORBIDDEN, "invalid host").into_response();
    }

    // 用網址上的 token 換 cookie。
    if let Some(t) = query_token(&req) {
        if ct_eq(t, &state.token) {
            let mut res = Redirect::to(req.uri().path()).into_response();
            let cookie = format!("{COOKIE_NAME}={}; HttpOnly; SameSite=Strict; Path=/", state.token);
            res.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).unwrap());
            return res;
        }
        return (StatusCode::UNAUTHORIZED, "invalid token").into_response();
    }

    let authed = cookie_token(&req).or_else(|| bearer_token(&req)).is_some_and(|t| ct_eq(t, &state.token));
    if req.uri().path().starts_with("/api/") && !authed {
        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    if !authed {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            "<h1>請從啟動時開啟的網址進入</h1><p>重新啟動 erp 程式會自動開啟正確網址。</p>",
        )
            .into_response();
    }
    next.run(req).await
}

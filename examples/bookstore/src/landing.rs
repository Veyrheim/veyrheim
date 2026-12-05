//! Bookstore landing page served at `GET /`, linking to every `/api` section and live
//! interactive documentation UI.

use axum::response::Html;

const LANDING_HTML: &str = include_str!("landing.html");

/// Serves the editorial Bookstore landing page at `GET /`.
pub async fn index() -> Html<&'static str> {
    Html(LANDING_HTML)
}

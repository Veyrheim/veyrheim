//! Veyrheim Nordic landing page served at `GET /`, introducing the framework architecture,
//! capabilities, and live API documentation surfaces under `/api`.

use axum::response::Html;

const LANDING_HTML: &str = include_str!("landing.html");

/// Serves the Veyrheim Bulma landing page at `GET /`.
pub async fn index() -> Html<&'static str> {
    Html(LANDING_HTML)
}

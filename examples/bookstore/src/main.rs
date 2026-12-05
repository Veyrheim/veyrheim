//! Binary entry point for the Veyrheim bookstore example.

use anyhow::Result;
use axum::Router;
use axum::routing::get;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    bookstore::load_env();

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let database_url = bookstore::resolve_database_url()?;
    let jwt_secret = std::env::var("JWT_SECRET")
        .unwrap_or_else(|_| bookstore::auth::DEFAULT_JWT_SECRET.to_owned());

    let db = bookstore::setup_database(&database_url).await?;
    let app = bookstore::build_app_with_jwt_secret(&db, jwt_secret)?;
    if app.handle_cli_hook().await? {
        return Ok(());
    }

    bookstore::seed_sample_data(&db).await?;
    let router = Router::new()
        .route("/", get(bookstore::landing::index))
        .merge(app.into_router());

    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("Bookstore listening on http://{addr}");
    tracing::info!("Landing Page:    http://{addr}/");
    tracing::info!("API Entrypoint:  http://{addr}/api");
    tracing::info!("Hydra Docs:      http://{addr}/api/docs.jsonld");
    tracing::info!("Swagger UI:      http://{addr}/api/docs");
    tracing::info!("ReDoc UI:        http://{addr}/api/redoc");
    tracing::info!("Scalar UI:       http://{addr}/api/scalar");
    tracing::info!("OpenAPI JSON:    http://{addr}/api/docs.json");
    tracing::info!("Book Schema:     http://{addr}/api/schemas/Book.json");
    tracing::info!("Authors JSON-LD: http://{addr}/api/authors");
    tracing::info!("Books JSON-LD:   http://{addr}/api/books");
    tracing::info!("Reviews JSON-LD: http://{addr}/api/reviews");
    tracing::info!("Book Statuses:   http://{addr}/api/book-statuses");
    tracing::info!("Quotes (no SQL): http://{addr}/api/quotes");
    axum::serve(listener, router).await?;
    Ok(())
}

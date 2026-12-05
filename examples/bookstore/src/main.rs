//! Binary entry point for the Veyrheim bookstore example.

use anyhow::Result;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let database_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned());
    let db = bookstore::setup_database(&database_url).await?;
    bookstore::seed_sample_data(&db).await?;
    let router = bookstore::build_app(&db)?.into_router();

    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("Bookstore API listening on http://{addr}");
    tracing::info!("Entrypoint:      http://{addr}/");
    tracing::info!("Hydra Docs:      http://{addr}/docs.jsonld");
    tracing::info!("Swagger UI:      http://{addr}/docs");
    tracing::info!("ReDoc UI:        http://{addr}/redoc");
    tracing::info!("Scalar UI:       http://{addr}/scalar");
    tracing::info!("OpenAPI JSON:    http://{addr}/docs.json");
    tracing::info!("Book Schema:     http://{addr}/schemas/Book.json");
    tracing::info!("Authors JSON-LD: http://{addr}/authors");
    tracing::info!("Books JSON-LD:   http://{addr}/books");
    tracing::info!("Reviews JSON-LD: http://{addr}/reviews");
    tracing::info!("Book Statuses:   http://{addr}/book-statuses");
    tracing::info!("Quotes (no SQL): http://{addr}/quotes");
    axum::serve(listener, router).await?;
    Ok(())
}

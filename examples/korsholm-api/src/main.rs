//! Binary entry point for **Korsholm Atelier Commerce API**.

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("korsholm_api=info,tower_http=info,warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_owned());
    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set; configure it in `.env` or your environment")?;
    let db = korsholm_api::init_db(&database_url).await?;
    let app = korsholm_api::build_app(db)?;

    if app.handle_cli_hook().await? {
        return Ok(());
    }

    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("Korsholm Atelier API listening on http://{addr}");
    tracing::info!("Interactive Docs (Scalar):  http://{addr}/api/scalar");
    tracing::info!("Swagger UI:                 http://{addr}/api/docs");
    tracing::info!("ReDoc:                      http://{addr}/api/redoc");
    tracing::info!("OpenAPI 3.1 JSON:           http://{addr}/api/docs.json");
    tracing::info!("Hydra Entrypoint:           http://{addr}/api");
    tracing::info!("Health Check:               http://{addr}/health");
    axum::serve(listener, korsholm_api::into_http_router(app)).await?;
    Ok(())
}

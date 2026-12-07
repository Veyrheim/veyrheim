//! Binary entry point for **Korsholm Atelier Commerce API**.

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("korsholm_api=info,tower_http=info,warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set; configure it in `.env` or your environment")?;
    let db = korsholm_api::init_db(&database_url).await?;
    let app = korsholm_api::build_app(db)?;

    tracing::info!(
        "Korsholm Atelier API listening on http://{}",
        app.bind_addr()
    );
    app.serve().await?;
    Ok(())
}

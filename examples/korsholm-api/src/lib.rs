//! **Korsholm Atelier** — production JSON-LD / Hydra e-commerce API for a Scandinavian clothing
//! brand, built with **Veyrheim**.
//!
//! Modules in `src/` are discovered automatically via [`veyrheim::discover_modules!`], application
//! and OpenAPI settings live in `config/`, and all resources, authenticators, security voters, and
//! lifecycle hooks self-register via compile-time interface tagging.

veyrheim::discover_modules!();

use sea_orm::{DatabaseConnection, DbErr};
use veyrheim::{App, BuiltApp};

use crate::jwt_authenticator::JwtConfig;

/// Connects to the configured file-backed SQLite `database_url` via `veyrheim::orm::connect`.
///
/// # Errors
///
/// Returns [`DbErr`] if `database_url` is invalid or unreachable.
pub async fn init_db(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    veyrheim::orm::connect(database_url).await
}

/// Builds the complete Veyrheim [`BuiltApp`] from `config/` using `JWT_SECRET` from the
/// environment.
///
/// # Errors
///
/// Returns an error if `JWT_SECRET` is missing/too short, `config/` is invalid, or any required
/// provider, processor, or shared state is missing.
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, Box<dyn std::error::Error>> {
    let jwt = JwtConfig::from_env()?;
    build_app_with_jwt(db, &jwt)
}

/// Builds the complete Veyrheim [`BuiltApp`] from `config/` with an explicit [`JwtConfig`].
///
/// # Errors
///
/// Returns an error if `config/` is invalid or any required provider, processor, or shared state
/// is missing.
pub fn build_app_with_jwt(
    db: DatabaseConnection,
    jwt: &JwtConfig,
) -> Result<BuiltApp, Box<dyn std::error::Error>> {
    Ok(App::auto()?.state(db).state(jwt.clone()).build()?)
}

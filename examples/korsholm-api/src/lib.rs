//! **Korsholm Atelier** — production JSON-LD / Hydra e-commerce API for a Scandinavian clothing
//! brand, built with **Veyrheim**.

pub mod address;
pub mod audit_hook;
pub mod cart;
pub mod cart_item;
pub mod category;
pub mod collection;
pub mod jwt_authenticator;
pub mod openapi;
pub mod order;
pub mod order_item;
pub mod ownership_voter;
pub mod product;
pub mod product_variant;
pub mod promo_code;
pub mod reference;
pub mod review;
pub mod user;

use axum::Router;
use axum::response::Redirect;
use axum::routing::get;
use sea_orm::{DatabaseConnection, DbErr};
use veyrheim::cache::InMemoryCachePurger;
use veyrheim::{App, BuildError, BuiltApp};

use crate::address::Address;
use crate::cart::Cart;
use crate::cart_item::CartItem;
use crate::category::Category;
use crate::collection::Collection;
use crate::jwt_authenticator::{JwtAuthenticator, JwtConfig};
use crate::order::Order;
use crate::order_item::OrderItem;
use crate::product::Product;
use crate::product_variant::ProductVariant;
use crate::promo_code::PromoCode;
use crate::reference::{ClothingSize, OrderStatus};
use crate::review::Review;
use crate::user::User;

/// Connects to the configured file-backed SQLite `database_url` via `veyrheim::orm::connect`.
///
/// # Errors
///
/// Returns [`DbErr`] if `database_url` is invalid or unreachable.
pub async fn init_db(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    veyrheim::orm::connect(database_url).await
}

/// Builds the complete Veyrheim [`BuiltApp`] using `JWT_SECRET` from the environment.
///
/// # Errors
///
/// Returns an error if `JWT_SECRET` is missing/too short or if any required provider, processor,
/// or shared state is missing.
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, Box<dyn std::error::Error>> {
    let jwt = JwtConfig::from_env()?;
    Ok(build_app_with_jwt(db, &jwt)?)
}

/// Builds the complete Veyrheim [`BuiltApp`] with an explicit [`JwtConfig`].
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider, processor, or shared state is missing.
pub fn build_app_with_jwt(db: DatabaseConnection, jwt: &JwtConfig) -> Result<BuiltApp, BuildError> {
    App::new()
        .prefix("/api")
        .openapi_info(openapi::build_openapi_info())
        .customize_openapi(openapi::customize_openapi)
        .scalar_html(openapi::SCALAR_HTML)
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
        .state(db)
        .state(jwt.clone())
        .authenticator(JwtAuthenticator::from_config(jwt))
        .voter(ownership_voter::OwnershipVoter)
        .hook(audit_hook::AuditHook)
        .cache_purger(InMemoryCachePurger::new())
        .resource::<User>()
        .resource::<Category>()
        .resource::<Collection>()
        .resource::<Product>()
        .resource::<ProductVariant>()
        .resource::<Address>()
        .resource::<PromoCode>()
        .resource::<Cart>()
        .resource::<CartItem>()
        .resource::<Order>()
        .resource::<OrderItem>()
        .resource::<Review>()
        .resource::<OrderStatus>()
        .resource::<ClothingSize>()
        .build()
}

/// Wraps a [`BuiltApp`] with root navigation (`/ -> /api/scalar`) and `/health` readiness routes.
pub fn into_http_router(app: BuiltApp) -> Router {
    Router::new()
        .route("/", get(|| async { Redirect::temporary("/api/scalar") }))
        .route("/health", get(openapi::health_handler))
        .merge(app.into_router())
}

//! Axum HTTP layer and application builder for **Veyrheim**.
//!
//! `veyrheim-axum` bridges `veyrheim-core` contracts and `veyrheim-jsonld` representations to an
//! `axum::Router`:
//!
//! - Application builder ([`App`], [`BuiltApp`], [`BuildError`]) with fail-fast provider/processor
//!   registration validation at [`App::build`].
//! - Strict JSON-LD content negotiation (`406 Not Acceptable` / `415 Unsupported Media Type`) with
//!   optional `application/json` compatibility alias (ADR 0002).
//! - End-to-end request pipelines for `GET` item, `GET` collection, `POST`, `PATCH`, and `DELETE`.
//! - Optional OpenAPI 3.1 JSON endpoint and Swagger UI mounting.

pub mod app;
pub mod handlers;
pub mod negotiation;
pub mod response;

pub use app::{App, BuildError, BuiltApp};
pub use negotiation::{ExpectedContentType, NegotiationConfig};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_axum::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

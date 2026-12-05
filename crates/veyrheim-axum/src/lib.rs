//! Axum HTTP layer and application builder for **Veyrheim**.
//!
//! `veyrheim-axum` bridges `veyrheim-core` contracts and `veyrheim-jsonld` representations to an
//! `axum::Router`:
//!
//! - Application builder (`App`) and typed provider/processor registry with fail-fast validation
//!   at `App::build()`.
//! - Strict JSON-LD content negotiation (`406 Not Acceptable` / `415 Unsupported Media Type`).
//! - End-to-end request pipelines for `GET` item, `GET` collection, `POST`, `PUT`, `PATCH`,
//!   `DELETE`, and custom operations.
//! - Hydra `Link` header injection, entrypoint, context routes, and optional OpenAPI docs routes.
//! - Pluggable authentication and security enforcement.
//!
//! See `docs/adr/0001-architecture.md` and `docs/adr/0002-content-negotiation-and-jsonld.md`.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_axum::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

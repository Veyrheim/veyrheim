//! HTTP transport layer and application builder for **Veyrheim**.
//!
//! Bridges [`crate::core`] contracts, [`crate::jsonld`] representations, and [`crate::schema`]
//! builders to an Axum HTTP router:
//!
//! - Application builder ([`App`], [`BuiltApp`], [`BuildError`]) with fail-fast provider/processor
//!   registration validation at [`App::build`].
//! - Automatic Hydra Entrypoint (`/`), standalone JSON-LD contexts (`/contexts/*`), Hydra
//!   `ApiDocumentation` (`/docs.jsonld`), JSON Schema Draft 2020-12 (`/schemas/*.json`), and RFC
//!   8288 `Link` headers.
//! - Strict JSON-LD content negotiation (`406 Not Acceptable` / `415 Unsupported Media Type`) with
//!   optional `application/json` compatibility alias (ADR 0002).
//! - End-to-end request pipelines for `GET`, `GetCollection`, subresources, `POST`, `PUT`,
//!   `PATCH`, and `DELETE`, honoring status code, `Deprecation`, and `Sunset` operation overrides.
//! - Optional OpenAPI 3.1, Swagger UI, ReDoc, and Scalar mounting.

pub mod app;
pub(crate) mod cli_hook;
pub mod custom_handlers;
pub mod decorate;
pub(crate) mod docs;
#[cfg(feature = "config")]
mod from_config;
pub mod handlers;
pub mod negotiation;
pub mod response;

pub use app::{App, BuildError, BuiltApp, HealthRouteConfig};
#[cfg(feature = "auto-discovery")]
pub use app::{DiscoveredAuthenticator, DiscoveredHook, DiscoveredResource, DiscoveredVoter};
pub use negotiation::{ExpectedContentType, NegotiationConfig};

/// Internal re-exports used by macro-generated auto-discovery code.
#[doc(hidden)]
pub mod __private {
    #[cfg(feature = "auto-discovery")]
    pub use inventory;
}

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim::http::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! OpenAPI 3.1 and JSON Schema generation for **Veyrheim**.
//!
//! Generates OpenAPI 3.1 specifications and JSON-LD-flavored schemas directly from the
//! compile-time [`veyrheim_core::ResourceMetadata`] registered on an application.

pub mod builder;

pub use builder::{OpenApiInfo, build_openapi};
pub use utoipa;

/// Target OpenAPI specification version emitted by this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim_openapi::OPENAPI_VERSION, "3.1.0");
/// ```
pub const OPENAPI_VERSION: &str = "3.1.0";

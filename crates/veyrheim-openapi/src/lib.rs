//! OpenAPI 3.1 and JSON Schema generation for **Veyrheim**.
//!
//! Generates OpenAPI 3.1 specifications and JSON-LD-flavored schemas directly from the
//! compile-time `ResourceMetadata` registered on an application, covering:
//!
//! - Per-group read, write, and merge-patch JSON-LD schemas (`@context`, `@id`, `@type`).
//! - `hydra:Collection`, `hydra:view`, `hydra:search`, and `hydra:Error` component schemas.
//! - Filter, ordering, and pagination query parameters.
//! - Security schemes, operation deprecations, and examples.
//! - Optional interactive documentation UIs (Swagger UI, ReDoc, Scalar).
//!
//! See `docs/adr/0001-architecture.md` and `PARITY.md` for phase milestones.

/// Target OpenAPI specification version emitted by this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim_openapi::OPENAPI_VERSION, "3.1.0");
/// ```
pub const OPENAPI_VERSION: &str = "3.1.0";

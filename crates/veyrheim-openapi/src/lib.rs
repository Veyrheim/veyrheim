//! OpenAPI 3.1 and JSON Schema Draft 2020-12 generation for **Veyrheim**.
//!
//! Generates OpenAPI 3.1 specifications and standalone JSON-LD-flavored JSON Schemas directly from
//! the compile-time [`veyrheim_core::ResourceMetadata`] registered on an application.

pub mod builder;
pub mod schema;

pub use builder::{OpenApiInfo, build_openapi, build_openapi_with_schemas};
pub use schema::{
    JSON_SCHEMA_DRAFT_2020_12, SchemaTarget, build_constraint_violation_json_schema,
    build_constraint_violation_json_schema_with_prefix, build_hydra_error_json_schema,
    build_hydra_error_json_schema_with_prefix, build_resource_json_schema,
    build_resource_json_schema_with_prefix,
};
pub use utoipa;

/// Target OpenAPI specification version emitted by this crate.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim_openapi::OPENAPI_VERSION, "3.1.0");
/// ```
pub const OPENAPI_VERSION: &str = "3.1.0";

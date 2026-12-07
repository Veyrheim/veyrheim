//! OpenAPI 3.1 and JSON Schema Draft 2020-12 generation for **Veyrheim**.
//!
//! Generates OpenAPI 3.1 specifications directly from the compile-time
//! [`crate::core::ResourceMetadata`] registered on an application, and re-exports the
//! standalone JSON Schema Draft 2020-12 builders from [`crate::schema`].

pub mod builder;
pub use crate::schema;

pub use crate::schema::{
    JSON_SCHEMA_DRAFT_2020_12, SchemaTarget, build_constraint_violation_json_schema,
    build_constraint_violation_json_schema_with_prefix, build_hydra_error_json_schema,
    build_hydra_error_json_schema_with_prefix, build_resource_json_schema,
    build_resource_json_schema_with_prefix,
};
pub use builder::{
    OpenApiInfo, OpenApiLogo, OpenApiTagGroup, build_openapi, build_openapi_with_schemas,
    register_health_endpoint,
};
pub use utoipa;

/// Target OpenAPI specification version emitted by this module.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim::openapi::OPENAPI_VERSION, "3.1.0");
/// ```
pub const OPENAPI_VERSION: &str = "3.1.0";

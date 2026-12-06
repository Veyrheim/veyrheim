//! Reusable ORM building blocks for **Veyrheim** state providers and processors.
//!
//! By design, Veyrheim resources never carry persistence or object-mapper attributes. All data
//! access and model-to-resource mapping lives explicitly in user-written providers and
//! processors. This crate provides ergonomic, zero-magic helpers:
//!
//! - [`OrmQueryExt`]: `.apply_filters(ctx.filters(), col_map)` and
//!   `.apply_order(ctx.order(), col_map)` powered by exhaustive `match` over generated
//!   `{Resource}Filterable` enums.
//! - [`paginate()`] & [`paginate_cursor()`]: numbered, partial (no-count), and cursor pagination.
//! - [`ensure_iri_exists()`] & [`find_by_uri_variables()`]: IRI existence validation and typed
//!   primary-key lookups.
//! - [`db_err_to_api_error()`] & [`OrmResultExt`]: maps database errors ([`sea_orm::DbErr`]) to
//!   [`crate::core::ApiError`].
//!
//! # Layer boundaries
//!
//! This crate depends only on `veyrheim-core` and the ORM driver; it never pulls in HTTP server or
//! JSON-LD concerns.

pub mod connect;
pub mod error;
pub mod paginate;
pub mod query;
pub mod relation;
pub mod resource;

pub use connect::{
    DbBackendKind, ParsedDatabaseUrl, connect, connect_from_env, parse_database_url,
    redact_database_url, validate_database_url,
};
pub use error::{OrmResultExt, db_err_to_api_error};
pub use paginate::{paginate, paginate_cursor};
pub use query::OrmQueryExt;
pub use relation::{ensure_iri_exists, find_by_uri_variables};
pub use resource::{
    OrmCollectionProvider, OrmCreateProcessor, OrmDeleteProcessor, OrmItemProvider,
    OrmMutableResource, OrmProcessor, OrmProvider, OrmResource, OrmUpdateProcessor,
};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim::orm::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! Reusable SeaORM building blocks for **Veyrheim** state providers and processors.
//!
//! By design, Veyrheim resources never carry persistence or object-mapper attributes. All data
//! access and model-to-resource mapping lives explicitly in user-written providers and
//! processors. This crate provides ergonomic, zero-magic helpers:
//!
//! - [`SeaOrmQueryExt`]: `.apply_filters(ctx.filters(), col_map)` and
//!   `.apply_order(ctx.order(), col_map)` powered by exhaustive `match` over generated
//!   `{Resource}Filterable` enums.
//! - [`paginate()`] & [`paginate_cursor()`]: numbered, partial (no-count), and cursor pagination.
//! - [`ensure_iri_exists()`] & [`find_by_uri_variables()`]: IRI existence validation and typed
//!   primary-key lookups.
//! - [`db_err_to_api_error()`] & [`SeaOrmResultExt`]: maps [`sea_orm::DbErr`] to
//!   [`veyrheim_core::ApiError`].
//!
//! # Layer boundaries
//!
//! This crate depends only on `veyrheim-core` and `sea-orm`; it never pulls in `axum` or JSON-LD
//! concerns.

pub mod error;
pub mod paginate;
pub mod query;
pub mod relation;

pub use error::{SeaOrmResultExt, db_err_to_api_error};
pub use paginate::{paginate, paginate_cursor};
pub use query::SeaOrmQueryExt;
pub use relation::{ensure_iri_exists, find_by_uri_variables};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_seaorm::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! Reusable SeaORM building blocks for **Veyrheim** state providers and processors.
//!
//! By design, Veyrheim resources never carry persistence or object-mapper attributes. All data
//! access and model-to-resource mapping lives explicitly in user-written providers and
//! processors. This crate provides ergonomic, zero-magic helpers to eliminate repetitive SeaORM
//! boilerplate:
//!
//! - `apply_filters`: translates typed resource filters using an exhaustive
//!   `Fn(R::Filterable) -> Entity::Column` closure.
//! - `apply_order`: translates typed resource ordering using the same exhaustive mapper.
//! - `paginate`: executes page-based, partial, or cursor queries and produces a `Page<R>` via an
//!   explicit mapping closure.
//! - `find_by_uri_variables` and IRI existence/resolution helpers.
//! - `sea_orm::DbErr` to `veyrheim_core::ApiError` conversions.
//!
//! # Layer boundaries
//!
//! This crate depends only on `veyrheim-core` and `sea-orm`; it never pulls in `axum` or JSON-LD
//! concerns.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_seaorm::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! Reusable SeaORM building blocks for **Veyrheim** state providers and processors.
//!
//! By design, Veyrheim resources never carry persistence or object-mapper attributes. All data
//! access and model-to-resource mapping lives explicitly in user-written providers and
//! processors. This crate provides ergonomic, zero-magic helpers:
//!
//! - [`paginate()`]: executes a paginated SeaORM `Select` query and produces a [`veyrheim_core::Page`]
//!   given an explicit model-to-resource mapping closure.
//! - [`db_err_to_api_error`] & [`SeaOrmResultExt`]: maps [`sea_orm::DbErr`] to
//!   [`veyrheim_core::ApiError`].
//!
//! # Layer boundaries
//!
//! This crate depends only on `veyrheim-core` and `sea-orm`; it never pulls in `axum` or JSON-LD
//! concerns.

pub mod error;
pub mod paginate;

pub use error::{SeaOrmResultExt, db_err_to_api_error};
pub use paginate::paginate;

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_seaorm::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

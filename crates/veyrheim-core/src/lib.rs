//! Transport- and persistence-agnostic core primitives for **Veyrheim**.
//!
//! `veyrheim-core` defines the foundational contracts shared across the framework without
//! depending on any HTTP server (`axum`), serialization format, or database library (`sea-orm`):
//!
//! - Compile-time resource metadata (`ResourceMetadata`, `OperationMetadata`, `PropertyMetadata`).
//! - The `ApiResource` trait implemented by `#[derive(ApiResource)]`.
//! - State access traits (`ItemProvider`, `CollectionProvider`, `Processor`) and their
//!   resource-typed contexts (`ItemContext`, `CollectionContext`, `ProcessContext`).
//! - Pagination (`Page<R>`), typed filters, sorting, and RFC 7396 merge-patch field wrappers.
//! - Relation wrappers (`Iri<T>`, `Embedded<T>`).
//! - Validation and error abstractions (`ApiError`, `ConstraintViolation`).
//!
//! # Layer boundaries
//!
//! This crate **must never** depend on `axum`, `sea-orm`, `utoipa`, or any database/HTTP driver.
//! Integrations live in dedicated sibling crates (`veyrheim-axum`, `veyrheim-seaorm`,
//! `veyrheim-jsonld`, `veyrheim-openapi`, etc.).
//!
//! See `docs/adr/0001-architecture.md` for the complete architectural design.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_core::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! Transport- and persistence-agnostic core primitives for **Veyrheim**.
//!
//! `veyrheim-core` defines the foundational contracts shared across the framework without
//! depending on any HTTP server (`axum`), serialization format, or database library (`sea-orm`):
//!
//! - Compile-time resource metadata ([`ResourceMetadata`], [`OperationMetadata`],
//!   [`PropertyMetadata`]).
//! - The [`ApiResource`] contract implemented by `#[derive(ApiResource)]`.
//! - State access traits ([`ItemProvider`], [`CollectionProvider`], [`Processor`]) and their
//!   resource-typed contexts ([`ItemContext`], [`CollectionContext`], [`ProcessContext`]).
//! - Pagination ([`Page`], [`PageMode`], [`PaginationInput`], [`PaginationConfig`]).
//! - RFC 7396 merge-patch wrapper ([`PatchField`]).
//! - Typed provider/processor registry ([`StateRegistry`], [`ResolveOperations`]).
//! - Errors and validation violations ([`ApiError`], [`StatusCode`], [`ConstraintViolation`]).
//!
//! # Layer boundaries
//!
//! This crate **must never** depend on `axum`, `sea-orm`, `utoipa`, or any database/HTTP driver.
//! Integrations live in dedicated sibling crates (`veyrheim-axum`, `veyrheim-seaorm`,
//! `veyrheim-jsonld`, `veyrheim-openapi`, etc.).

pub mod error;
pub mod metadata;
pub mod pagination;
pub mod patch;
pub mod registry;
pub mod resource;
pub mod state;

pub use error::{ApiError, ConstraintViolation, StatusCode};
pub use metadata::{
    HttpMethod, OperationKind, OperationMetadata, PaginationConfig, PropertyMetadata, PropertyType,
    ResourceMetadata,
};
pub use pagination::{Page, PageMode, PaginationInput};
pub use patch::PatchField;
pub use registry::{
    BindingRole, MissingBinding, ResolveOperations, ResolvedOperation, ResolvedResourceOperations,
    StateRegistry,
};
pub use resource::{ApiResource, ResourceId, SingleId, UriVariables};
pub use state::{
    BoxFuture, CollectionContext, CollectionProvider, ErasedCollectionProvider, ErasedItemProvider,
    ErasedProcessor, ItemContext, ItemProvider, Principal, ProcessContext, Processor,
};
pub use uuid::Uuid;

/// Internal re-exports consumed by code generated from `#[derive(ApiResource)]`.
#[doc(hidden)]
pub mod __private {
    pub use serde;
}

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_core::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

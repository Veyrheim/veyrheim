//! Transport- and persistence-agnostic core primitives for **Veyrheim**.
//!
//! `veyrheim-core` defines the foundational contracts shared across the framework without
//! depending on any HTTP server (`axum`), serialization format, or database library (`sea-orm`):
//!
//! - Compile-time resource metadata ([`ResourceMetadata`], [`OperationMetadata`],
//!   [`PropertyMetadata`], [`FilterMetadata`]).
//! - The [`ApiResource`] contract implemented by `#[derive(ApiResource)]`.
//! - State access traits ([`ItemProvider`], [`CollectionProvider`], [`Processor`]) and their
//!   resource-typed contexts ([`ItemContext`], [`CollectionContext`], [`ProcessContext`]).
//! - Typed filters, ordering, sparse fieldsets, and [`CustomFilter`].
//! - Relation wrappers ([`Iri`], [`Embedded`]).
//! - Validation ([`ValidateResource`], [`ValidationContext`], `garde` integration).
//! - Pagination ([`Page`], [`PageMode`], [`PaginationInput`], [`PaginationConfig`]).
//! - RFC 7396 merge-patch wrapper ([`PatchField`]).
//! - Typed provider/processor registry ([`StateRegistry`], [`ResolveOperations`]).
//! - Errors and validation violations ([`ApiError`], [`StatusCode`], [`ConstraintViolation`]).
//!
//! # Layer boundaries
//!
//! This crate **must never** depend on `axum`, `sea-orm`, `utoipa`, or any database/HTTP driver.

pub mod error;
pub mod filter;
pub mod metadata;
pub mod pagination;
pub mod patch;
pub mod registry;
pub mod relation;
pub mod resource;
pub mod state;
pub mod validation;

pub use chrono::{DateTime, Utc};
pub use error::{ApiError, ConstraintViolation, StatusCode};
pub use filter::{
    BooleanFilter, CustomFilter, DateFilter, DateNullManagement, ExactFilter, ExistsFilter,
    FilterCondition, FilterQueryParam, FilterScalar, FilterValueType, NoFilterable, NoFilters,
    NumericFilter, OrderSpec, QueryParams, RangeFilter, ResourceFilters, SearchFilter,
    SearchStrategy, SortDirection, parse_bool_query, parse_order_query, parse_sparse_fields,
};
pub use garde;
pub use metadata::{
    FilterKind, FilterMetadata, HttpMethod, OperationKind, OperationMetadata, PaginationConfig,
    PropertyMetadata, PropertyType, RelationKind, ResourceMetadata, UriVariableMetadata,
};
pub use pagination::{Page, PageMode, PaginationInput};
pub use patch::PatchField;
pub use registry::{
    BindingRole, MissingBinding, ResolveOperations, ResolvedOperation, ResolvedResourceOperations,
    StateRegistry,
};
pub use relation::{Embedded, Iri};
pub use resource::{ApiResource, ResourceId, SingleId, UriVariables};
pub use rust_decimal::Decimal;
pub use state::{
    BoxFuture, CollectionContext, CollectionProvider, ErasedCollectionProvider, ErasedItemProvider,
    ErasedProcessor, ErasedSubresourceCollectionProvider, ItemContext, ItemProvider, Principal,
    ProcessContext, Processor, SubresourceCollectionAdapter,
};
pub use uuid::Uuid;
pub use validation::{
    ValidateResource, ValidationContext, report_to_violations, validate_with_garde_context,
    validate_with_garde_unit, when_group,
};

/// Internal re-exports consumed by code generated from `#[derive(ApiResource)]`.
#[doc(hidden)]
pub mod __private {
    pub use serde;
    pub use serde_json;
}

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_core::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

//! **Veyrheim** — a compile-time JSON-LD / Hydra REST API framework for Rust inspired by
//! PHP API Platform (v4.2+).
//!
//! # Fixed architectural pillars
//!
//! 1. **JSON-LD + Hydra is the sole wire format.**
//! 2. **API resources are pure contracts** — never persistence entities, with zero mapping
//!    attributes.
//! 3. **Explicit per-operation data access** via typed state providers ([`ItemProvider`],
//!    [`CollectionProvider`]) and state processors ([`Processor`]).
//!
//! # Examples
//!
//! ```
//! assert_eq!(veyrheim::jsonld::JSONLD_MEDIA_TYPE, "application/ld+json");
//! ```

/// Transport- and persistence-agnostic core traits, metadata, and primitives.
pub use veyrheim_core as core;
/// JSON-LD and Hydra serialization layer.
pub use veyrheim_jsonld as jsonld;
/// Procedural macros (`#[derive(ApiResource)]`, etc.).
pub use veyrheim_macros as macros;

pub use veyrheim_core::{
    ApiError, ApiResource, AsyncDispatchProcessor, AsyncMessage, AuthRequest, Authenticator,
    BooleanFilter, CacheHeadersConfig, CollectionContext, CollectionProvider, ConstraintViolation,
    CustomFilter, DateFilter, DateNullManagement, DateTime, Decimal, Embedded, EnumVariantResource,
    ExactFilter, ExistsFilter, FilterCondition, FilterQueryParam, FilterScalar, HookEvent,
    HookStage, Iri, ItemContext, ItemProvider, LifecycleHook, MercureMetadata, MessageDispatcher,
    NumericFilter, OrderSpec, Page, PageMode, PaginationConfig, PaginationInput, PatchField,
    Principal, ProcessContext, Processor, QueryParams, RangeFilter, ResourceFilters,
    ResourceMetadata, SearchFilter, SearchStrategy, SecurityCheckContext, SecurityEvaluator,
    SecurityExpr, SecurityVoter, SingleId, SortDirection, StateRegistry, StatusCode,
    TypedSecurityGuard, Utc, Uuid, ValidateResource, ValidationContext, Vote, garde, when_group,
};
pub use veyrheim_macros::{ApiResource, processor, provider};

/// Axum HTTP transport and `App` builder.
#[cfg(feature = "axum")]
pub use veyrheim_axum as axum;

#[cfg(feature = "axum")]
pub use veyrheim_axum::{App, BuildError, BuiltApp};

/// OpenAPI 3.1 and JSON Schema generation.
#[cfg(feature = "openapi")]
pub use veyrheim_openapi as openapi;

/// Reusable SeaORM query, filter, ordering, and pagination helpers.
#[cfg(feature = "seaorm")]
pub use veyrheim_seaorm as seaorm;

/// Mercure real-time JSON-LD publishing decorator.
#[cfg(feature = "mercure")]
pub use veyrheim_mercure as mercure;

/// HTTP caching (`ETag`, `Cache-Control`) and IRI invalidation.
#[cfg(feature = "cache")]
pub use veyrheim_cache as cache;

/// Testing client, JSON-LD/Hydra assertions, and in-memory fakes.
#[cfg(feature = "test-utils")]
pub use veyrheim_test as test;

/// Internal macro invoked by `#[derive(ApiResource)]` to opt into `inventory`-based resource
/// auto-discovery when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(all(feature = "auto-discovery", feature = "axum"))]
#[macro_export]
macro_rules! __register_discovered_resource {
    ($ty:ty) => {
        $crate::core::__private::inventory::submit! {
            $crate::core::DiscoveredResourceMeta {
                metadata: <$ty as $crate::core::ApiResource>::METADATA,
            }
        }
        $crate::axum::__private::inventory::submit! {
            $crate::axum::DiscoveredResource {
                short_name: <$ty as $crate::core::ApiResource>::METADATA.short_name,
                register: |app| app.resource::<$ty>(),
            }
        }
    };
}

/// Internal macro invoked by `#[derive(ApiResource)]` when `auto-discovery` is enabled without
/// `axum`.
#[doc(hidden)]
#[cfg(all(feature = "auto-discovery", not(feature = "axum")))]
#[macro_export]
macro_rules! __register_discovered_resource {
    ($ty:ty) => {
        $crate::core::__private::inventory::submit! {
            $crate::core::DiscoveredResourceMeta {
                metadata: <$ty as $crate::core::ApiResource>::METADATA,
            }
        }
    };
}

/// Internal no-op macro invoked by `#[derive(ApiResource)]` when `auto-discovery` is disabled.
#[doc(hidden)]
#[cfg(not(feature = "auto-discovery"))]
#[macro_export]
macro_rules! __register_discovered_resource {
    ($ty:ty) => {};
}

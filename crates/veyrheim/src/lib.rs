//! **Veyrheim** — a compile-time JSON-LD / Hydra REST API framework for Rust.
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
    ApiDto, ApiError, ApiResource, AppManifest, AsyncDispatchProcessor, AsyncMessage, AuthRequest,
    Authenticator, BooleanFilter, CacheHeadersConfig, CacheManifest, CollectionContext,
    CollectionProvider, ConstraintViolation, ContainerManifest, CustomFilter, DateFilter,
    DateNullManagement, DateTime, Decimal, DtoSchemaMetadata, Embedded, EndpointsManifest,
    EnumVariantResource, ExactFilter, ExistsFilter, FilterCondition, FilterManifest,
    FilterQueryParam, FilterScalar, HookEvent, HookStage, Iri, ItemContext, ItemProvider,
    LifecycleHook, MANIFEST_ARG, MANIFEST_BEGIN_MARKER, MANIFEST_END_MARKER, MANIFEST_ENV_VAR,
    MANIFEST_FRAMED_ENV_VAR, MANIFEST_SCHEMA_VERSION, ManifestSource, MessageDispatcher,
    NumericFilter, OperationDtoSchemas, OperationManifest, OrderSpec, PURGE_IRIS_ARG,
    PURGE_IRIS_ENV_VAR, Page, PageMode, PaginationConfig, PaginationInput, PatchField, Principal,
    ProcessContext, Processor, PropertyManifest, QueryParams, RangeFilter, ResourceFilters,
    ResourceManifest, ResourceMetadata, RouteKind, RouteManifest, SchemaFieldMetadata,
    SearchFilter, SearchStrategy, SecurityCheckContext, SecurityEvaluator, SecurityExpr,
    SecurityManifest, SecurityVoter, SingleId, SortDirection, StateRegistry, StatusCode,
    TypedSecurityGuard, Utc, Uuid, ValidateResource, ValidationContext, Vote, garde, when_group,
};
pub use veyrheim_macros::{ApiDto, ApiResource, processor, provider};

/// HTTP transport and `App` builder.
#[cfg(feature = "http")]
pub use veyrheim_http as http;

#[cfg(feature = "http")]
pub use veyrheim_http::{App, BuildError, BuiltApp};

/// OpenAPI 3.1 and JSON Schema generation.
#[cfg(feature = "openapi")]
pub use veyrheim_openapi as openapi;

/// Reusable ORM query, filter, ordering, and pagination helpers.
#[cfg(feature = "orm")]
pub use veyrheim_orm as orm;

/// HTTP caching (`ETag`, `Cache-Control`) and IRI invalidation.
#[cfg(feature = "cache")]
pub use veyrheim_cache as cache;

/// Testing client, JSON-LD/Hydra assertions, and in-memory fakes.
#[cfg(feature = "test-utils")]
pub use veyrheim_test as test;

/// Internal macro invoked by `#[derive(ApiResource)]` to opt into compile-time resource
/// auto-discovery when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(all(feature = "auto-discovery", feature = "http"))]
#[macro_export]
macro_rules! __register_discovered_resource {
    ($ty:ty) => {
        $crate::core::__private::inventory::submit! {
            $crate::core::DiscoveredResourceMeta {
                metadata: <$ty as $crate::core::ApiResource>::METADATA,
            }
        }
        $crate::http::__private::inventory::submit! {
            $crate::http::DiscoveredResource {
                short_name: <$ty as $crate::core::ApiResource>::METADATA.short_name,
                register: |app| app.resource::<$ty>(),
            }
        }
    };
}

/// Internal macro invoked by `#[derive(ApiResource)]` when `auto-discovery` is enabled without
/// `http`.
#[doc(hidden)]
#[cfg(all(feature = "auto-discovery", not(feature = "http")))]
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

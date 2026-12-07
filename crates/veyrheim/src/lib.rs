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

pub mod core;
pub mod jsonld;
pub mod schema;

/// Procedural macros (`#[api_resource]`, `#[api_dto]`, `#[provider]`, `#[processor]`,
/// `#[authenticator]`, `#[voter]`, `#[hook]`, `discover_modules!`, plus lower-level derives).
#[cfg(feature = "macros")]
pub use veyrheim_macros as macros;

#[cfg(feature = "config")]
pub mod config;

#[cfg(feature = "http")]
pub mod http;

#[cfg(feature = "openapi")]
pub mod openapi;

#[cfg(feature = "orm")]
pub mod orm;

#[cfg(feature = "cache")]
pub mod cache;

#[cfg(feature = "test-utils")]
pub mod test;

pub use crate::core::{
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

#[cfg(feature = "macros")]
pub use veyrheim_macros::{
    ApiDto, ApiResource, api_dto, api_resource, authenticator, discover_modules, hook, processor,
    provider, voter,
};

#[cfg(feature = "http")]
pub use crate::http::{App, BuildError, BuiltApp, HealthRouteConfig};

#[cfg(feature = "config")]
pub use crate::config::{ConfigError, VeyrheimConfig};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Internal macro invoked by `#[derive(ApiResource)]` to opt into compile-time resource
/// auto-discovery when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(feature = "auto-discovery")]
#[macro_export]
macro_rules! __register_discovered_resource {
    ($ty:ty) => {
        $crate::http::__private::inventory::submit! {
            $crate::http::DiscoveredResource {
                short_name: <$ty as $crate::core::ApiResource>::METADATA.short_name,
                register: |app| app.resource::<$ty>(),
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

/// Internal macro invoked by `#[veyrheim::authenticator(...)]` to opt into compile-time service
/// discovery when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(feature = "auto-discovery")]
#[macro_export]
macro_rules! __register_discovered_authenticator {
    ($ty:ty) => {
        $crate::http::__private::inventory::submit! {
            $crate::http::DiscoveredAuthenticator {
                type_name: ::core::any::type_name::<$ty>,
                build: |registry| {
                    let instance = <$ty>::from_registry(registry)?;
                    ::core::result::Result::Ok(::std::sync::Arc::new(instance))
                },
            }
        }
    };
}

/// Internal no-op macro invoked by `#[veyrheim::authenticator(...)]` when `auto-discovery` is
/// disabled.
#[doc(hidden)]
#[cfg(not(feature = "auto-discovery"))]
#[macro_export]
macro_rules! __register_discovered_authenticator {
    ($ty:ty) => {};
}

/// Internal macro invoked by `#[veyrheim::voter(...)]` to opt into compile-time service discovery
/// when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(feature = "auto-discovery")]
#[macro_export]
macro_rules! __register_discovered_voter {
    ($ty:ty) => {
        $crate::http::__private::inventory::submit! {
            $crate::http::DiscoveredVoter {
                type_name: ::core::any::type_name::<$ty>,
                build: |registry| {
                    let instance = <$ty>::from_registry(registry)?;
                    ::core::result::Result::Ok(::std::sync::Arc::new(instance))
                },
            }
        }
    };
}

/// Internal no-op macro invoked by `#[veyrheim::voter(...)]` when `auto-discovery` is disabled.
#[doc(hidden)]
#[cfg(not(feature = "auto-discovery"))]
#[macro_export]
macro_rules! __register_discovered_voter {
    ($ty:ty) => {};
}

/// Internal macro invoked by `#[veyrheim::hook(...)]` to opt into compile-time service discovery
/// when the `auto-discovery` feature is enabled.
#[doc(hidden)]
#[cfg(feature = "auto-discovery")]
#[macro_export]
macro_rules! __register_discovered_hook {
    ($ty:ty, $priority:expr) => {
        $crate::http::__private::inventory::submit! {
            $crate::http::DiscoveredHook {
                type_name: ::core::any::type_name::<$ty>,
                priority: $priority,
                build: |registry| {
                    let instance = <$ty>::from_registry(registry)?;
                    ::core::result::Result::Ok(::std::sync::Arc::new(instance))
                },
            }
        }
    };
}

/// Internal no-op macro invoked by `#[veyrheim::hook(...)]` when `auto-discovery` is disabled.
#[doc(hidden)]
#[cfg(not(feature = "auto-discovery"))]
#[macro_export]
macro_rules! __register_discovered_hook {
    ($ty:ty, $priority:expr) => {};
}

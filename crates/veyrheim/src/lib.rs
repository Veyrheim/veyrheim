//! **Veyrheim** — a compile-time JSON-LD / Hydra REST API framework for Rust inspired by
//! PHP API Platform (v4.2+).
//!
//! # Fixed architectural pillars
//!
//! 1. **JSON-LD + Hydra is the sole wire format.**
//! 2. **API resources are pure contracts** — never persistence entities, with zero mapping
//!    attributes.
//! 3. **Explicit per-operation data access** via typed state providers (`ItemProvider`,
//!    `CollectionProvider`) and state processors (`Processor`).
//!
//! # Crate re-exports
//!
//! This facade crate re-exports the core crates unconditionally and optional integration crates
//! behind Cargo feature flags:
//!
//! - `axum` *(default)* — Axum HTTP transport and `App` builder (`veyrheim-axum`).
//! - `openapi` *(default)* — OpenAPI 3.1 schema generation (`veyrheim-openapi`).
//! - `swagger-ui`, `redoc`, `scalar` — interactive documentation UIs.
//! - `seaorm` — SeaORM provider/processor helpers (`veyrheim-seaorm`).
//! - `mercure` — Mercure real-time updates decorator (`veyrheim-mercure`).
//! - `cache` — HTTP caching and IRI invalidation (`veyrheim-cache`).
//! - `auto-discovery` — optional `inventory`-based resource registration.
//! - `test-utils` — test client, JSON-LD/Hydra assertions, and in-memory fakes (`veyrheim-test`).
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

/// Axum HTTP transport and `App` builder.
#[cfg(feature = "axum")]
pub use veyrheim_axum as axum;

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

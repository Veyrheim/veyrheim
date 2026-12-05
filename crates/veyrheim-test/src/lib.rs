//! Testing utilities, JSON-LD/Hydra assertions, and in-memory fakes for **Veyrheim**.
//!
//! Inspired by PHP API Platform's `ApiTestCase`, `veyrheim-test` lets you test full JSON-LD /
//! Hydra APIs in-process without spinning up a database or network socket:
//!
//! - [`TestClient`] & [`TestResponse`] — ergonomic JSON-LD / Merge Patch request builder and
//!   chainable assertions wrapping an `axum::Router` or [`veyrheim_axum::BuiltApp`].
//! - JSON-LD, Hydra, and JSON Schema Draft 2020-12 assertions ([`assert_json_contains`],
//!   [`assert_matches_resource_schema`], [`assert_matches_collection_schema`],
//!   [`assert_hydra_collection`], [`assert_hydra_view`], [`assert_hydra_error`],
//!   [`assert_constraint_violation`]).
//! - [`InMemoryStore`] & [`StaticFixtureProvider`] — generic in-memory `ItemProvider`,
//!   `CollectionProvider`, and `Processor` fakes supporting UUID v7, sequential integer, or custom
//!   ID assignment.

pub mod assertions;
pub mod client;
pub mod fakes;

pub use assertions::{
    assert_constraint_violation, assert_hydra_collection, assert_hydra_error, assert_hydra_view,
    assert_json_contains, assert_matches_collection_schema, assert_matches_resource_schema,
    validate_against_json_schema,
};
pub use client::{TestClient, TestResponse};
pub use fakes::{InMemoryStore, StaticFixtureProvider};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_test::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

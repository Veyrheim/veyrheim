//! Testing utilities, JSON-LD/Hydra assertions, and in-memory fakes for **Veyrheim**.
//!
//! Designed to test Veyrheim resources and request pipelines without requiring a database:
//!
//! - In-process HTTP test client wrapping an `axum::Router`.
//! - JSON-LD and Hydra assertions (`assert_json_contains`, `assert_matches_resource_schema`,
//!   `hydra:Collection` pagination/view assertions).
//! - Generic in-memory `ItemProvider`, `CollectionProvider`, and `Processor` fakes.
//!
//! Core test helpers begin in Phase 1 and are expanded in Phase 6.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_test::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

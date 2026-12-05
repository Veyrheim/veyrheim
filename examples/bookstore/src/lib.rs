//! **Bookstore** — the reference example application for **Veyrheim**.
//!
//! Progressive milestones:
//! - **Phase 1**: `Book` resource backed by `veyrheim-seaorm` providers and processors, served
//!   with JSON-LD / Hydra, Swagger UI, and SQLite in-memory integration tests.
//! - **Phase 2**: `Author` and `Review` resources, `Iri<T>` / `Embedded<T>` relations,
//!   `/authors/{id}/books` subresource, filters, sorting, pagination, and validation.
//! - **Phase 4**: A non-SQL resource backed by an in-memory / HTTP provider, plus JWT
//!   authentication and security rules.

/// Bookstore example crate version.
///
/// # Examples
///
/// ```
/// assert!(!bookstore::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

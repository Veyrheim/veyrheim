//! Mercure real-time update publishing for **Veyrheim**.
//!
//! Publishes JSON-LD resource updates to a Mercure hub on create, update, and delete operations.
//! Implemented as a composable `Processor` decorator so real-time broadcasting can be attached
//! without modifying resource declarations or persistence processors.
//!
//! Planned for Phase 5; see `PARITY.md` and `docs/adr/0001-architecture.md`.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_mercure::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

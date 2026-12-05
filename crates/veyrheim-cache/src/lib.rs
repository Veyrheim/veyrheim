//! HTTP caching and IRI-based cache invalidation for **Veyrheim**.
//!
//! Provides `ETag`, `Last-Modified`, `Cache-Control`, and `Vary` header generation together with
//! invalidation hooks keyed by canonical resource IRI and tag.
//!
//! Planned for Phase 5; see `PARITY.md` and `docs/adr/0001-architecture.md`.

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_cache::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

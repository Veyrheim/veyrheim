//! HTTP caching (`ETag`, `Last-Modified`, `Cache-Control`, `Vary`, `Cache-Tags`) and IRI-based
//! cache invalidation (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`) for **Veyrheim**.
//!
//! See ADR 0006 for architectural rationale.

pub mod headers;
pub mod purger;
mod sha256;

pub use headers::{
    CACHE_TAGS_HEADER, compute_strong_etag, compute_weak_etag, extract_cache_tags,
    format_cache_control, format_cache_tags, format_http_date, format_vary, is_not_modified_since,
    matches_if_none_match,
};
pub use purger::{
    CacheError, CachePurger, DEFAULT_BAN_HEADER, ErasedCachePurger, ErasedInvalidatingDecorator,
    InMemoryCachePurger, InvalidatingProcessorDecorator, SharedErasedProcessor, VarnishBanPurger,
    cache_invalidation_decorator, collect_invalidation_iris,
};

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_cache::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

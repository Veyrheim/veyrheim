//! JSON-LD and Hydra representation layer for **Veyrheim**.
//!
//! JSON-LD + Hydra is Veyrheim's sole wire format. This crate transforms `veyrheim-core`
//! metadata and typed resource DTOs into compliant JSON-LD and Hydra documents without
//! depending on any HTTP framework or database library:
//!
//! - Resource item envelopes (`@context`, `@id`, `@type`) via [`serialize_item`].
//! - `hydra:Collection` responses (`hydra:member`, `hydra:totalItems`, `hydra:view`) via
//!   [`serialize_collection`].
//! - Hydra error responses (`hydra:Error` and `ConstraintViolation` with RFC 9457 fields) via
//!   [`serialize_error`].

pub mod collection;
pub mod context;
pub mod error;
pub mod item;

pub use collection::serialize_collection;
pub use context::{ContextMode, HYDRA_VOCAB, build_inline_context_map, build_resource_context};
pub use error::serialize_error;
pub use item::{serialize_item, serialize_member_item};

/// Canonical JSON-LD media type.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim_jsonld::JSONLD_MEDIA_TYPE, "application/ld+json");
/// ```
pub const JSONLD_MEDIA_TYPE: &str = "application/ld+json";

/// Canonical RFC 7396 JSON Merge Patch media type used for `PATCH` requests.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     veyrheim_jsonld::MERGE_PATCH_MEDIA_TYPE,
///     "application/merge-patch+json"
/// );
/// ```
pub const MERGE_PATCH_MEDIA_TYPE: &str = "application/merge-patch+json";

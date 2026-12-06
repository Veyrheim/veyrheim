//! JSON-LD and Hydra representation layer for **Veyrheim**.
//!
//! JSON-LD + Hydra is Veyrheim's sole wire format. This crate transforms `veyrheim-core`
//! metadata and typed resource DTOs into compliant JSON-LD and Hydra documents without
//! depending on any HTTP framework or database library:
//!
//! - Resource item envelopes (`@context`, `@id`, `@type`), sparse fieldsets, and `max_depth`
//!   compaction via [`serialize_item`] / [`serialize_item_with_options`].
//! - `hydra:Collection` responses (`hydra:member`, `hydra:totalItems`, query-preserving
//!   `hydra:view`, and `hydra:search` `hydra:IriTemplate`) via [`serialize_collection`] /
//!   [`serialize_collection_with_options`].
//! - External `@context` documents (`/contexts/{ShortName}`, `/contexts/Entrypoint`,
//!   `/contexts/Error`, `/contexts/ConstraintViolation`).
//! - Hydra API Entrypoint (`/`) via [`build_entrypoint`] and `hydra:ApiDocumentation`
//!   (`/docs.jsonld`) via [`build_api_documentation`].
//! - Hydra error responses (`hydra:Error` and `ConstraintViolation` with RFC 9457 fields) via
//!   [`serialize_error`].

pub mod collection;
pub mod context;
pub mod docs;
pub mod entrypoint;
pub mod error;
pub mod item;
pub mod search;

pub use collection::{serialize_collection, serialize_collection_with_options};
pub use context::{
    ContextMode, HYDRA_API_DOCS_LINK_REL, HYDRA_VOCAB, build_constraint_violation_context_document,
    build_entrypoint_context_document, build_error_context_document, build_hydra_link_header,
    build_inline_context_map, build_inline_context_map_with_docs, build_resource_context,
    build_resource_context_document, build_resource_context_with_prefix, join_prefix,
    normalize_prefix,
};
pub use docs::{HydraDocInfo, build_api_documentation};
pub use entrypoint::{build_entrypoint, build_entrypoint_at, entrypoint_property_name};
pub use error::{serialize_error, serialize_error_with_prefix};
pub use item::{
    SerializeOptions, serialize_custom_dto, serialize_custom_dto_with_prefix, serialize_item,
    serialize_item_with_options, serialize_member_item, serialize_member_item_with_options,
};
pub use search::build_hydra_search;

/// Canonical JSON-LD media type.
///
/// # Examples
///
/// ```
/// assert_eq!(veyrheim::jsonld::JSONLD_MEDIA_TYPE, "application/ld+json");
/// ```
pub const JSONLD_MEDIA_TYPE: &str = "application/ld+json";

/// Canonical RFC 7396 JSON Merge Patch media type used for `PATCH` requests.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     veyrheim::jsonld::MERGE_PATCH_MEDIA_TYPE,
///     "application/merge-patch+json"
/// );
/// ```
pub const MERGE_PATCH_MEDIA_TYPE: &str = "application/merge-patch+json";

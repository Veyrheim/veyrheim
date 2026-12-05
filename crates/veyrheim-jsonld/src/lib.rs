//! JSON-LD and Hydra representation layer for **Veyrheim**.
//!
//! JSON-LD + Hydra is Veyrheim's sole wire format. This crate transforms `veyrheim-core`
//! metadata and typed resource DTOs into compliant JSON-LD and Hydra documents without
//! depending on any HTTP framework or database library:
//!
//! - Resource envelopes with `@context`, `@id`, `@type`, and custom property IRIs.
//! - External `@context` documents (`/contexts/{ShortName}`) and inline context support.
//! - `hydra:Collection` responses with `hydra:member`, `hydra:totalItems`, `hydra:view`, and
//!   `hydra:search` (`hydra:IriTemplate`).
//! - API entrypoint (`/`) and `hydra:ApiDocumentation` (`/docs.jsonld`).
//! - Hydra error responses (`hydra:Error` + RFC 9457 fields) and constraint violation lists.
//!
//! See `docs/adr/0002-content-negotiation-and-jsonld.md` for format and `@context` decisions.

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

//! JSON-LD `@context` emission strategy and vocabulary constants.

use serde_json::{Map, Value};
use veyrheim_core::ResourceMetadata;

/// Hydra core vocabulary namespace IRI.
pub const HYDRA_VOCAB: &str = "http://www.w3.org/ns/hydra/core#";

/// Controls how `@context` is embedded in JSON-LD item and collection responses.
///
/// See ADR 0002 for rationale.
///
/// # Examples
///
/// ```
/// use veyrheim_jsonld::ContextMode;
///
/// assert_eq!(ContextMode::default(), ContextMode::External);
/// ```
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ContextMode {
    /// Emits a compact external reference such as `"@context": "/contexts/Book"`.
    #[default]
    External,
    /// Emits an inline `@context` object containing `@vocab`, `hydra`, and declared property IRIs.
    Inline,
}

/// Builds the JSON-LD `@context` value for a resource according to `mode`.
pub fn build_resource_context(metadata: &ResourceMetadata, mode: ContextMode) -> Value {
    match mode {
        ContextMode::External => Value::String(format!("/contexts/{}", metadata.short_name)),
        ContextMode::Inline => Value::Object(build_inline_context_map(metadata)),
    }
}

/// Builds the full `@context` JSON object for a resource (used by inline mode and `/contexts/{ShortName}`).
pub fn build_inline_context_map(metadata: &ResourceMetadata) -> Map<String, Value> {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String("/docs.jsonld#".to_owned()),
    );
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));
    for prop in metadata.properties {
        if let Some(iri) = prop.iri {
            ctx.insert(
                prop.serialized_name.to_owned(),
                Value::String(iri.to_owned()),
            );
        }
    }
    ctx
}

/// Builds the JSON-LD `@type` value from [`ResourceMetadata`].
pub fn build_resource_type(metadata: &ResourceMetadata) -> Value {
    match metadata.jsonld_types {
        [] => Value::String(metadata.short_name.to_owned()),
        [single] => Value::String((*single).to_owned()),
        many => Value::Array(
            many.iter()
                .map(|iri| Value::String((*iri).to_owned()))
                .collect(),
        ),
    }
}

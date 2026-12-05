//! JSON-LD `@context` emission strategy, vocabulary constants, and `/contexts/{ShortName}`
//! document builders.

use serde_json::{Map, Value};
use veyrheim_core::{RelationKind, ResourceMetadata};

/// Hydra core vocabulary namespace IRI.
pub const HYDRA_VOCAB: &str = "http://www.w3.org/ns/hydra/core#";

/// HTTP `Link` header relation URI advertising the Hydra `ApiDocumentation` endpoint.
pub const HYDRA_API_DOCS_LINK_REL: &str = "http://www.w3.org/ns/hydra/core#apiDocumentation";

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

/// Normalizes a route prefix such as `"api"`, `"/api"`, or `"/api/"` into `""` (empty) or
/// `"/api"` (leading slash, no trailing slash).
pub fn normalize_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim().trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{trimmed}")
    }
}

/// Joins an optional API route prefix (such as `"/api"`) with a sub-path (such as `"/docs"` or
/// `"/"`), avoiding double-prefixing if `path` already starts with `prefix`.
pub fn join_prefix(prefix: &str, path: &str) -> String {
    let norm_prefix = normalize_prefix(prefix);
    let trimmed_path = path.trim();
    let norm_path = if trimmed_path.is_empty() || trimmed_path == "/" {
        "/".to_owned()
    } else if trimmed_path.starts_with('/') {
        trimmed_path.to_owned()
    } else {
        format!("/{trimmed_path}")
    };

    if norm_prefix.is_empty() {
        return norm_path;
    }
    if norm_path == "/" {
        return norm_prefix;
    }
    if norm_path == norm_prefix || norm_path.starts_with(&format!("{norm_prefix}/")) {
        return norm_path;
    }
    format!("{norm_prefix}{norm_path}")
}

/// Formats the RFC 8288 `Link` header pointing to `docs_jsonld_path` (for example `"/docs.jsonld"`).
///
/// # Examples
///
/// ```
/// use veyrheim_jsonld::build_hydra_link_header;
///
/// assert_eq!(
///     build_hydra_link_header("/docs.jsonld"),
///     r#"</docs.jsonld>; rel="http://www.w3.org/ns/hydra/core#apiDocumentation""#
/// );
/// ```
pub fn build_hydra_link_header(docs_jsonld_path: &str) -> String {
    format!("<{docs_jsonld_path}>; rel=\"{HYDRA_API_DOCS_LINK_REL}\"")
}

/// Builds the JSON-LD `@context` value for a resource according to `mode`.
pub fn build_resource_context(metadata: &ResourceMetadata, mode: ContextMode) -> Value {
    build_resource_context_with_prefix(metadata, mode, "", "/docs.jsonld")
}

/// Builds the JSON-LD `@context` value for a resource using an explicit API route prefix (e.g.
/// `"/api"`) and Hydra documentation path (e.g. `"/api/docs.jsonld"`).
pub fn build_resource_context_with_prefix(
    metadata: &ResourceMetadata,
    mode: ContextMode,
    api_prefix: &str,
    docs_jsonld_path: &str,
) -> Value {
    match mode {
        ContextMode::External => Value::String(join_prefix(
            api_prefix,
            &format!("/contexts/{}", metadata.short_name),
        )),
        ContextMode::Inline => Value::Object(build_inline_context_map_with_docs(
            metadata,
            docs_jsonld_path,
        )),
    }
}

/// Builds the compact inline `@context` map for a resource.
pub fn build_inline_context_map(metadata: &ResourceMetadata) -> Map<String, Value> {
    build_inline_context_map_with_docs(metadata, "/docs.jsonld")
}

/// Builds the compact inline `@context` map for a resource referencing `docs_jsonld_path`.
pub fn build_inline_context_map_with_docs(
    metadata: &ResourceMetadata,
    docs_jsonld_path: &str,
) -> Map<String, Value> {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String(format!("{docs_jsonld_path}#")),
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

/// Builds a standalone JSON-LD context document served at `GET /contexts/{ShortName}`.
///
/// Maps `@vocab`, `hydra`, custom property IRIs (e.g. `https://schema.org/name`), and `@type:
/// "@id"` annotations for [`veyrheim_core::Iri`] relation properties.
pub fn build_resource_context_document(
    metadata: &ResourceMetadata,
    docs_jsonld_path: &str,
) -> Value {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String(format!("{docs_jsonld_path}#")),
    );
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));

    for prop in metadata.properties {
        let term_iri = prop.iri.map_or_else(
            || format!("{}/{}", metadata.short_name, prop.serialized_name),
            str::to_owned,
        );

        let term_value = match prop.relation {
            RelationKind::Iri { .. } => {
                let mut rel = Map::new();
                rel.insert("@id".to_owned(), Value::String(term_iri));
                rel.insert("@type".to_owned(), Value::String("@id".to_owned()));
                Value::Object(rel)
            }
            RelationKind::None | RelationKind::Embedded { .. } => Value::String(term_iri),
        };
        ctx.insert(prop.serialized_name.to_owned(), term_value);
    }

    let mut root = Map::new();
    root.insert("@context".to_owned(), Value::Object(ctx));
    Value::Object(root)
}

/// Builds the standalone JSON-LD context document served at `GET /contexts/Entrypoint`.
pub fn build_entrypoint_context_document(
    resources: &[&'static ResourceMetadata],
    docs_jsonld_path: &str,
) -> Value {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String(format!("{docs_jsonld_path}#")),
    );
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));

    for resource in resources {
        let key = crate::entrypoint::entrypoint_property_name(resource.short_name);
        let mut entry = Map::new();
        entry.insert("@id".to_owned(), Value::String(format!("Entrypoint/{key}")));
        entry.insert("@type".to_owned(), Value::String("@id".to_owned()));
        ctx.insert(key, Value::Object(entry));
    }

    let mut root = Map::new();
    root.insert("@context".to_owned(), Value::Object(ctx));
    Value::Object(root)
}

/// Builds the standalone JSON-LD context document served at `GET /contexts/Error`.
pub fn build_error_context_document(docs_jsonld_path: &str) -> Value {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String(format!("{docs_jsonld_path}#")),
    );
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));
    ctx.insert("title".to_owned(), Value::String("hydra:title".to_owned()));
    ctx.insert(
        "detail".to_owned(),
        Value::String("hydra:description".to_owned()),
    );
    ctx.insert(
        "status".to_owned(),
        Value::String("Error/status".to_owned()),
    );
    ctx.insert("type".to_owned(), Value::String("Error/type".to_owned()));

    let mut root = Map::new();
    root.insert("@context".to_owned(), Value::Object(ctx));
    Value::Object(root)
}

/// Builds the standalone JSON-LD context document served at `GET /contexts/ConstraintViolation`.
pub fn build_constraint_violation_context_document(docs_jsonld_path: &str) -> Value {
    let mut ctx = Map::new();
    ctx.insert(
        "@vocab".to_owned(),
        Value::String(format!("{docs_jsonld_path}#")),
    );
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));
    ctx.insert("title".to_owned(), Value::String("hydra:title".to_owned()));
    ctx.insert(
        "detail".to_owned(),
        Value::String("hydra:description".to_owned()),
    );
    ctx.insert(
        "status".to_owned(),
        Value::String("ConstraintViolation/status".to_owned()),
    );
    ctx.insert(
        "type".to_owned(),
        Value::String("ConstraintViolation/type".to_owned()),
    );
    ctx.insert(
        "violations".to_owned(),
        Value::String("ConstraintViolation/violations".to_owned()),
    );
    ctx.insert(
        "propertyPath".to_owned(),
        Value::String("ConstraintViolation/propertyPath".to_owned()),
    );
    ctx.insert(
        "message".to_owned(),
        Value::String("ConstraintViolation/message".to_owned()),
    );

    let mut root = Map::new();
    root.insert("@context".to_owned(), Value::Object(ctx));
    Value::Object(root)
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

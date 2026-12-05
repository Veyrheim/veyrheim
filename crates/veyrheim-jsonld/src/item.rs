//! JSON-LD item envelope serialization, sparse fieldsets, and `max_depth` compaction.

use serde_json::{Map, Value};
use veyrheim_core::{ApiError, ApiResource};

use crate::context::{
    ContextMode, build_resource_context_with_prefix, build_resource_type, join_prefix,
};

/// Options controlling JSON-LD item and collection serialization.
#[derive(Debug, Default, Clone)]
pub struct SerializeOptions<'a> {
    /// `@context` emission mode (`External` or `Inline`).
    pub context_mode: ContextMode,
    /// Optional API route prefix (for example `"/api"`) prepended to `/contexts/{ShortName}`.
    pub api_prefix: &'a str,
    /// Optional Hydra documentation path (defaults to `"{api_prefix}/docs.jsonld"`).
    pub docs_jsonld_path: Option<&'a str>,
    /// Active operation name (used to select per-operation normalization groups).
    pub operation_name: Option<&'a str>,
    /// Optional sparse fieldset whitelist (`?properties[]=...`).
    pub sparse_fields: Option<&'a [String]>,
    /// Optional serialized property names omitted due to property-level security rules.
    pub hidden_properties: Option<&'a [&'static str]>,
    /// Optional override for maximum [`veyrheim_core::Embedded`] nesting depth.
    pub max_depth: Option<usize>,
}

/// Wraps a custom per-operation output DTO JSON value as a JSON-LD object (`@context`, `@type`,
/// followed by all DTO fields in declaration order) when `value` is an object without `@context`.
pub fn serialize_custom_dto(
    metadata: &veyrheim_core::ResourceMetadata,
    value: Value,
    context_mode: ContextMode,
) -> Value {
    serialize_custom_dto_with_prefix(metadata, value, context_mode, "", "/docs.jsonld")
}

/// Wraps a custom per-operation output DTO JSON value using an explicit API route prefix and
/// Hydra documentation path.
pub fn serialize_custom_dto_with_prefix(
    metadata: &veyrheim_core::ResourceMetadata,
    value: Value,
    context_mode: ContextMode,
    api_prefix: &str,
    docs_jsonld_path: &str,
) -> Value {
    let Value::Object(fields) = value else {
        return value;
    };
    if fields.contains_key("@context") {
        return Value::Object(fields);
    }
    let mut obj = Map::with_capacity(fields.len() + 2);
    obj.insert(
        "@context".to_owned(),
        build_resource_context_with_prefix(metadata, context_mode, api_prefix, docs_jsonld_path),
    );
    if !fields.contains_key("@type") {
        obj.insert("@type".to_owned(), build_resource_type(metadata));
    }
    for (k, v) in fields {
        obj.insert(k, v);
    }
    Value::Object(obj)
}

/// Serializes a top-level [`ApiResource`] item as a JSON-LD document with `@context`, `@id`,
/// `@type`, and all readable properties from `R::ReadDto`.
///
/// # Errors
///
/// Returns `500 Internal Server Error` if the resource's read DTO fails to serialize into a JSON
/// object.
pub fn serialize_item<R: ApiResource>(
    resource: &R,
    context_mode: ContextMode,
) -> Result<Value, ApiError> {
    serialize_item_with_options(
        resource,
        &SerializeOptions {
            context_mode,
            ..SerializeOptions::default()
        },
    )
}

/// Serializes a top-level [`ApiResource`] item using explicit [`SerializeOptions`] (groups,
/// sparse fieldsets, and `max_depth`).
///
/// # Errors
///
/// Returns `500 Internal Server Error` if serialization fails.
pub fn serialize_item_with_options<R: ApiResource>(
    resource: &R,
    options: &SerializeOptions<'_>,
) -> Result<Value, ApiError> {
    let docs_path = options.docs_jsonld_path.map_or_else(
        || join_prefix(options.api_prefix, "/docs.jsonld"),
        str::to_owned,
    );
    let mut obj = Map::new();
    obj.insert(
        "@context".to_owned(),
        build_resource_context_with_prefix(
            R::METADATA,
            options.context_mode,
            options.api_prefix,
            &docs_path,
        ),
    );
    insert_item_body(resource, options, &mut obj)?;
    Ok(Value::Object(obj))
}

/// Serializes an [`ApiResource`] item without `@context` for inclusion inside `hydra:member`
/// arrays or embedded relations.
///
/// # Errors
///
/// Returns `500 Internal Server Error` if the resource's read DTO fails to serialize into a JSON
/// object.
pub fn serialize_member_item<R: ApiResource>(resource: &R) -> Result<Value, ApiError> {
    serialize_member_item_with_options(resource, &SerializeOptions::default())
}

/// Serializes a collection member item using explicit [`SerializeOptions`].
///
/// # Errors
///
/// Returns `500 Internal Server Error` if serialization fails.
pub fn serialize_member_item_with_options<R: ApiResource>(
    resource: &R,
    options: &SerializeOptions<'_>,
) -> Result<Value, ApiError> {
    let mut obj = Map::new();
    insert_item_body(resource, options, &mut obj)?;
    Ok(Value::Object(obj))
}

fn insert_item_body<R: ApiResource>(
    resource: &R,
    options: &SerializeOptions<'_>,
    target: &mut Map<String, Value>,
) -> Result<(), ApiError> {
    target.insert("@id".to_owned(), Value::String(resource.iri()));
    target.insert("@type".to_owned(), build_resource_type(R::METADATA));

    let dto_value = if let Some(op_name) = options.operation_name {
        resource.to_read_value_for_operation(op_name)?
    } else {
        serde_json::to_value(resource.to_read_dto()).map_err(|err| {
            ApiError::internal(format!("Failed to serialize resource read DTO: {err}"))
        })?
    };

    let Value::Object(fields) = dto_value else {
        return Err(ApiError::internal(
            "Resource read DTO must serialize to a JSON object.",
        ));
    };

    let effective_max_depth = options.max_depth.or(R::METADATA.max_depth);

    for (key, mut value) in fields {
        if let Some(hidden) = options.hidden_properties
            && hidden.iter().any(|name| *name == key)
        {
            continue;
        }
        if let Some(allowed) = options.sparse_fields
            && !allowed.iter().any(|name| name == &key)
        {
            continue;
        }
        if let Some(limit) = effective_max_depth {
            compact_embedded_beyond_depth(&mut value, 1, limit);
        }
        target.insert(key, value);
    }
    Ok(())
}

/// Walks nested values and compacts any JSON-LD embedded resource (an object carrying `@id`)
/// whose nesting depth exceeds `max_depth` into its `@id` IRI string.
fn compact_embedded_beyond_depth(value: &mut Value, current_depth: usize, max_depth: usize) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(iri)) = map.get("@id") {
                if current_depth > max_depth {
                    let iri_owned = iri.clone();
                    *value = Value::String(iri_owned);
                    return;
                }
                for (k, child) in map.iter_mut() {
                    if !k.starts_with('@') {
                        compact_embedded_beyond_depth(child, current_depth + 1, max_depth);
                    }
                }
            } else {
                for child in map.values_mut() {
                    compact_embedded_beyond_depth(child, current_depth, max_depth);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                compact_embedded_beyond_depth(item, current_depth, max_depth);
            }
        }
        _ => {}
    }
}

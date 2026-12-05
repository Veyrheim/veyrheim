//! JSON-LD item envelope serialization.

use serde_json::{Map, Value};
use veyrheim_core::{ApiError, ApiResource};

use crate::context::{ContextMode, build_resource_context, build_resource_type};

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
    let mut obj = Map::new();
    obj.insert(
        "@context".to_owned(),
        build_resource_context(R::METADATA, context_mode),
    );
    insert_item_body(resource, &mut obj)?;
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
    let mut obj = Map::new();
    insert_item_body(resource, &mut obj)?;
    Ok(Value::Object(obj))
}

fn insert_item_body<R: ApiResource>(
    resource: &R,
    target: &mut Map<String, Value>,
) -> Result<(), ApiError> {
    target.insert("@id".to_owned(), Value::String(resource.iri()));
    target.insert("@type".to_owned(), build_resource_type(R::METADATA));

    let dto_value = serde_json::to_value(resource.to_read_dto()).map_err(|err| {
        ApiError::internal(format!("Failed to serialize resource read DTO: {err}"))
    })?;

    let Value::Object(fields) = dto_value else {
        return Err(ApiError::internal(
            "Resource read DTO must serialize to a JSON object.",
        ));
    };

    for (key, value) in fields {
        target.insert(key, value);
    }
    Ok(())
}

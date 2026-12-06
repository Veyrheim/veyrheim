//! Hydra `hydra:Error` and `ConstraintViolation` serialization carrying RFC 9457 fields.

use crate::core::ApiError;
use serde_json::{Map, Value};

use crate::jsonld::context::join_prefix;

/// Serializes an [`ApiError`] into a JSON-LD Hydra error document carrying RFC 9457 fields
/// (`title`, `detail`, `status`, `type`) and optional `violations`.
///
/// # Examples
///
/// ```
/// use veyrheim::core::ApiError;
/// use veyrheim::jsonld::serialize_error;
///
/// let payload = serialize_error(&ApiError::not_found("Book 42 was not found"));
/// assert_eq!(payload["@type"], "hydra:Error");
/// assert_eq!(payload["status"], 404);
/// assert_eq!(payload["detail"], "Book 42 was not found");
/// ```
pub fn serialize_error(error: &ApiError) -> Value {
    serialize_error_with_prefix(error, "")
}

/// Serializes an [`ApiError`] into a JSON-LD Hydra error document with `@context` and `@id`
/// prefixed by `api_prefix` (for example `"/api"` -> `"/api/contexts/Error"`).
pub fn serialize_error_with_prefix(error: &ApiError, api_prefix: &str) -> Value {
    let mut obj = Map::new();

    if error.is_validation() {
        obj.insert(
            "@context".to_owned(),
            Value::String(join_prefix(api_prefix, "/contexts/ConstraintViolation")),
        );
        obj.insert(
            "@id".to_owned(),
            Value::String(error.error_type().to_owned()),
        );
        obj.insert(
            "@type".to_owned(),
            Value::String("ConstraintViolation".to_owned()),
        );
    } else {
        obj.insert(
            "@context".to_owned(),
            Value::String(join_prefix(api_prefix, "/contexts/Error")),
        );
        obj.insert(
            "@id".to_owned(),
            Value::String(join_prefix(
                api_prefix,
                &format!("/errors/{}", error.status().as_u16()),
            )),
        );
        obj.insert("@type".to_owned(), Value::String("hydra:Error".to_owned()));
    }

    obj.insert("title".to_owned(), Value::String(error.title().to_owned()));
    obj.insert(
        "detail".to_owned(),
        Value::String(error.detail().to_owned()),
    );
    obj.insert("status".to_owned(), Value::from(error.status().as_u16()));
    obj.insert(
        "type".to_owned(),
        Value::String(error.error_type().to_owned()),
    );

    if error.is_validation() {
        let violations = error
            .violations()
            .iter()
            .map(|v| {
                let mut item = Map::new();
                item.insert(
                    "propertyPath".to_owned(),
                    Value::String(v.property_path.clone()),
                );
                item.insert("message".to_owned(), Value::String(v.message.clone()));
                Value::Object(item)
            })
            .collect();
        obj.insert("violations".to_owned(), Value::Array(violations));
    }

    Value::Object(obj)
}

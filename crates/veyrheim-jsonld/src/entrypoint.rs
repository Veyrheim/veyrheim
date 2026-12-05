//! Hydra API Entrypoint (`GET /`) document generation.

use serde_json::{Map, Value};
use veyrheim_core::ResourceMetadata;

/// Converts a resource `short_name` (for example `"Book"` or `"BookReview"`) into its lowerCamelCase
/// entrypoint property name (`"book"`, `"bookReview"`).
///
/// # Examples
///
/// ```
/// use veyrheim_jsonld::entrypoint_property_name;
///
/// assert_eq!(entrypoint_property_name("Book"), "book");
/// assert_eq!(entrypoint_property_name("BookReview"), "bookReview");
/// ```
pub fn entrypoint_property_name(short_name: &str) -> String {
    let mut chars = short_name.chars();
    match chars.next() {
        Some(first) => {
            let mut out = String::with_capacity(short_name.len());
            out.extend(first.to_lowercase());
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

/// Builds the JSON-LD / Hydra Entrypoint document served at `GET /`, linking to every registered
/// resource's collection base path.
pub fn build_entrypoint(resources: &[&'static ResourceMetadata]) -> Value {
    build_entrypoint_at(resources, "/", "/contexts/Entrypoint")
}

/// Builds the JSON-LD / Hydra Entrypoint document served at `entrypoint_path` (for example
/// `"/api"`) with `@context` set to `context_path` (for example `"/api/contexts/Entrypoint"`).
pub fn build_entrypoint_at(
    resources: &[&'static ResourceMetadata],
    entrypoint_path: &str,
    context_path: &str,
) -> Value {
    let mut obj = Map::new();
    obj.insert(
        "@context".to_owned(),
        Value::String(context_path.to_owned()),
    );
    obj.insert("@id".to_owned(), Value::String(entrypoint_path.to_owned()));
    obj.insert("@type".to_owned(), Value::String("Entrypoint".to_owned()));

    for resource in resources {
        let key = entrypoint_property_name(resource.short_name);
        obj.insert(key, Value::String(resource.base_path.to_owned()));
    }

    Value::Object(obj)
}

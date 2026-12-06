//! Standalone JSON Schema (Draft 2020-12) generation for JSON-LD / Hydra resources and errors.
//!
//! Generates JSON Schema Draft 2020-12 documents directly from compile-time `ResourceMetadata`.
//! Generated schemas can be served over HTTP (e.g. `GET /schemas/{ShortName}.json`), exported for
//! client code generation, or used by test suites to validate JSON-LD payloads.

use serde_json::{Map, Value, json};
use veyrheim_core::{PropertyMetadata, PropertyType, RelationKind, ResourceMetadata};
use veyrheim_jsonld::join_prefix;

/// Canonical JSON Schema Draft 2020-12 meta-schema URI.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     veyrheim_openapi::JSON_SCHEMA_DRAFT_2020_12,
///     "https://json-schema.org/draft/2020-12/schema"
/// );
/// ```
pub const JSON_SCHEMA_DRAFT_2020_12: &str = "https://json-schema.org/draft/2020-12/schema";

/// Selects which JSON-LD representation of a resource to describe with JSON Schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaTarget {
    /// JSON-LD item envelope (`@context`, `@id`, `@type`, and readable properties).
    Item,
    /// `hydra:Collection` envelope (`hydra:member`, `hydra:totalItems`, `hydra:view`, `hydra:search`).
    Collection,
    /// Write input payload for `POST` and `PUT` (writable properties; required ones enforced).
    Write,
    /// RFC 7396 JSON Merge Patch payload for `PATCH` (all writable properties optional).
    Patch,
}

/// Builds a standalone JSON Schema Draft 2020-12 document for `resource` and `target`.
pub fn build_resource_json_schema(resource: &ResourceMetadata, target: SchemaTarget) -> Value {
    build_resource_json_schema_with_prefix(resource, target, "")
}

/// Builds a standalone JSON Schema Draft 2020-12 document for `resource` and `target`, prefixing
/// `$id` and `@context` examples with `api_prefix` (for example `"/api"`).
pub fn build_resource_json_schema_with_prefix(
    resource: &ResourceMetadata,
    target: SchemaTarget,
    api_prefix: &str,
) -> Value {
    match target {
        SchemaTarget::Item => build_item_json_schema(resource, api_prefix),
        SchemaTarget::Collection => build_collection_json_schema(resource, api_prefix),
        SchemaTarget::Write => build_write_json_schema(resource, false, api_prefix),
        SchemaTarget::Patch => build_write_json_schema(resource, true, api_prefix),
    }
}

/// Builds a standalone JSON Schema Draft 2020-12 document describing `hydra:Error`.
pub fn build_hydra_error_json_schema() -> Value {
    build_hydra_error_json_schema_with_prefix("")
}

/// Builds a standalone JSON Schema Draft 2020-12 document describing `hydra:Error` with `api_prefix`.
pub fn build_hydra_error_json_schema_with_prefix(api_prefix: &str) -> Value {
    json!({
        "$schema": JSON_SCHEMA_DRAFT_2020_12,
        "$id": join_prefix(api_prefix, "/schemas/HydraError.json"),
        "title": "HydraError",
        "description": "JSON-LD Hydra error response carrying RFC 9457 Problem Details fields.",
        "type": "object",
        "required": ["@type", "title", "detail", "status", "type"],
        "properties": {
            "@context": { "type": "string", "examples": [join_prefix(api_prefix, "/contexts/Error")] },
            "@id": { "type": "string" },
            "@type": { "const": "hydra:Error" },
            "title": { "type": "string" },
            "detail": { "type": "string" },
            "status": { "type": "integer", "minimum": 100, "maximum": 599 },
            "type": { "type": "string" }
        }
    })
}

/// Builds a standalone JSON Schema Draft 2020-12 document describing `ConstraintViolation`.
pub fn build_constraint_violation_json_schema() -> Value {
    build_constraint_violation_json_schema_with_prefix("")
}

/// Builds a standalone JSON Schema Draft 2020-12 document describing `ConstraintViolation` with
/// `api_prefix`.
pub fn build_constraint_violation_json_schema_with_prefix(api_prefix: &str) -> Value {
    json!({
        "$schema": JSON_SCHEMA_DRAFT_2020_12,
        "$id": join_prefix(api_prefix, "/schemas/ConstraintViolation.json"),
        "title": "ConstraintViolation",
        "description": "JSON-LD Hydra validation error listing per-property constraint violations.",
        "type": "object",
        "required": ["@type", "title", "detail", "status", "type", "violations"],
        "properties": {
            "@context": { "type": "string", "examples": [join_prefix(api_prefix, "/contexts/ConstraintViolation")] },
            "@id": { "type": "string" },
            "@type": { "const": "ConstraintViolation" },
            "title": { "type": "string" },
            "detail": { "type": "string" },
            "status": { "type": "integer", "const": 422 },
            "type": { "type": "string" },
            "violations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["propertyPath", "message"],
                    "properties": {
                        "propertyPath": { "type": "string" },
                        "message": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            }
        }
    })
}

fn build_item_json_schema(resource: &ResourceMetadata, api_prefix: &str) -> Value {
    let mut doc = Map::new();
    doc.insert(
        "$schema".to_owned(),
        Value::String(JSON_SCHEMA_DRAFT_2020_12.to_owned()),
    );
    doc.insert(
        "$id".to_owned(),
        Value::String(join_prefix(
            api_prefix,
            &format!("/schemas/{}.json", resource.short_name),
        )),
    );
    doc.insert(
        "title".to_owned(),
        Value::String(format!("{}.jsonld", resource.short_name)),
    );
    if let Some(desc) = resource.description {
        doc.insert("description".to_owned(), Value::String(desc.to_owned()));
    }
    doc.insert("type".to_owned(), Value::String("object".to_owned()));

    let (properties, required) = build_item_properties(resource, true, api_prefix);
    doc.insert("required".to_owned(), Value::Array(required));
    doc.insert("properties".to_owned(), Value::Object(properties));
    Value::Object(doc)
}

fn build_collection_json_schema(resource: &ResourceMetadata, api_prefix: &str) -> Value {
    let (member_props, member_required) = build_item_properties(resource, false, api_prefix);

    let mut member_schema = Map::new();
    member_schema.insert("type".to_owned(), Value::String("object".to_owned()));
    member_schema.insert("required".to_owned(), Value::Array(member_required));
    member_schema.insert("properties".to_owned(), Value::Object(member_props));

    let member_def_name = format!("{}.jsonld", resource.short_name);
    let mut defs = Map::new();
    defs.insert(member_def_name.clone(), Value::Object(member_schema));
    defs.insert(
        "HydraPartialCollectionView".to_owned(),
        json!({
            "type": "object",
            "required": ["@id", "@type"],
            "properties": {
                "@id": { "type": "string", "format": "iri-reference" },
                "@type": { "const": "hydra:PartialCollectionView" },
                "hydra:first": { "type": "string", "format": "iri-reference" },
                "hydra:last": { "type": "string", "format": "iri-reference" },
                "hydra:previous": { "type": "string", "format": "iri-reference" },
                "hydra:next": { "type": "string", "format": "iri-reference" }
            }
        }),
    );
    defs.insert(
        "HydraIriTemplate".to_owned(),
        json!({
            "type": "object",
            "required": ["@type", "hydra:template", "hydra:mapping"],
            "properties": {
                "@type": { "const": "hydra:IriTemplate" },
                "hydra:template": { "type": "string" },
                "hydra:variableRepresentation": { "type": "string" },
                "hydra:mapping": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["@type", "variable", "property", "required"],
                        "properties": {
                            "@type": { "const": "hydra:IriTemplateMapping" },
                            "variable": { "type": "string" },
                            "property": { "type": "string" },
                            "required": { "type": "boolean" }
                        }
                    }
                }
            }
        }),
    );

    json!({
        "$schema": JSON_SCHEMA_DRAFT_2020_12,
        "$id": join_prefix(api_prefix, &format!("/schemas/HydraCollection.{}.json", resource.short_name)),
        "title": format!("HydraCollection.{}", resource.short_name),
        "description": format!("Hydra collection of {} resources.", resource.short_name),
        "type": "object",
        "required": ["@context", "@id", "@type", "hydra:member"],
        "properties": {
            "@context": {
                "oneOf": [
                    { "type": "string" },
                    { "type": "object" }
                ]
            },
            "@id": { "type": "string", "format": "iri-reference" },
            "@type": { "const": "hydra:Collection" },
            "hydra:totalItems": { "type": "integer", "minimum": 0 },
            "hydra:member": {
                "type": "array",
                "items": { "$ref": format!("#/$defs/{member_def_name}") }
            },
            "hydra:view": { "$ref": "#/$defs/HydraPartialCollectionView" },
            "hydra:search": { "$ref": "#/$defs/HydraIriTemplate" }
        },
        "$defs": defs
    })
}

fn build_write_json_schema(resource: &ResourceMetadata, is_patch: bool, api_prefix: &str) -> Value {
    let suffix = if is_patch { "Patch" } else { "Write" };
    let mut properties = Map::new();
    let mut required = Vec::new();

    for prop in resource.properties.iter().filter(|p| p.writable) {
        properties.insert(
            prop.serialized_name.to_owned(),
            property_to_json_schema(prop),
        );
        if !is_patch && prop.required {
            required.push(Value::String(prop.serialized_name.to_owned()));
        }
    }

    let mut doc = Map::new();
    doc.insert(
        "$schema".to_owned(),
        Value::String(JSON_SCHEMA_DRAFT_2020_12.to_owned()),
    );
    doc.insert(
        "$id".to_owned(),
        Value::String(join_prefix(
            api_prefix,
            &format!("/schemas/{}{suffix}.json", resource.short_name),
        )),
    );
    doc.insert(
        "title".to_owned(),
        Value::String(format!("{}{suffix}", resource.short_name)),
    );
    doc.insert("type".to_owned(), Value::String("object".to_owned()));
    if !required.is_empty() {
        doc.insert("required".to_owned(), Value::Array(required));
    }
    doc.insert("properties".to_owned(), Value::Object(properties));
    doc.insert("additionalProperties".to_owned(), Value::Bool(false));
    Value::Object(doc)
}

fn build_item_properties(
    resource: &ResourceMetadata,
    include_context: bool,
    api_prefix: &str,
) -> (Map<String, Value>, Vec<Value>) {
    let mut properties = Map::new();
    let mut required = Vec::new();

    if include_context {
        properties.insert(
            "@context".to_owned(),
            json!({
                "oneOf": [
                    {
                        "type": "string",
                        "examples": [join_prefix(api_prefix, &format!("/contexts/{}", resource.short_name))]
                    },
                    { "type": "object" }
                ]
            }),
        );
        required.push(Value::String("@context".to_owned()));
    }

    properties.insert(
        "@id".to_owned(),
        json!({ "type": "string", "format": "iri-reference" }),
    );
    required.push(Value::String("@id".to_owned()));

    let type_schema = match resource.jsonld_types {
        [] => json!({ "const": resource.short_name }),
        [single] => json!({ "const": single }),
        many => json!({ "const": many }),
    };
    properties.insert("@type".to_owned(), type_schema);
    required.push(Value::String("@type".to_owned()));

    for prop in resource.properties.iter().filter(|p| p.readable) {
        properties.insert(
            prop.serialized_name.to_owned(),
            property_to_json_schema(prop),
        );
        if !prop.nullable {
            required.push(Value::String(prop.serialized_name.to_owned()));
        }
    }

    (properties, required)
}

fn property_to_json_schema(prop: &PropertyMetadata) -> Value {
    let type_field = |base: &str| {
        if prop.nullable {
            json!([base, "null"])
        } else {
            json!(base)
        }
    };

    let mut schema = match prop.relation {
        RelationKind::Iri { target } => json!({
            "type": type_field("string"),
            "format": "iri-reference",
            "description": format!("IRI reference to `{target}` resource.")
        }),
        RelationKind::Embedded { target, .. } => json!({
            "type": type_field("object"),
            "description": format!("Embedded {target} JSON-LD resource (or IRI string when max_depth is exceeded).")
        }),
        RelationKind::None => match prop.property_type {
            PropertyType::String | PropertyType::Decimal => json!({
                "type": type_field("string")
            }),
            PropertyType::Iri => json!({
                "type": type_field("string"),
                "format": "iri-reference"
            }),
            PropertyType::DateTime => json!({
                "type": type_field("string"),
                "format": "date-time"
            }),
            PropertyType::Uuid => json!({
                "type": type_field("string"),
                "format": "uuid"
            }),
            PropertyType::Integer => json!({
                "type": type_field("integer")
            }),
            PropertyType::Number => json!({
                "type": type_field("number")
            }),
            PropertyType::Boolean => json!({
                "type": type_field("boolean")
            }),
            PropertyType::Array => json!({
                "type": type_field("array"),
                "items": { "type": "string" }
            }),
            PropertyType::Object => json!({
                "type": type_field("object")
            }),
        },
    };

    if let Some(obj) = schema.as_object_mut() {
        if let Some(desc) = prop.description
            && !obj.contains_key("description")
        {
            obj.insert("description".to_owned(), Value::String(desc.to_owned()));
        }
        if let Some(example) = prop.example {
            obj.insert("examples".to_owned(), json!([example]));
        }
        if let Some(iri) = prop.iri {
            obj.insert("x-jsonld-iri".to_owned(), Value::String(iri.to_owned()));
        }
    }

    schema
}

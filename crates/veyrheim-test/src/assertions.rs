//! JSON-LD, Hydra, and JSON Schema Draft 2020-12 test assertions.

use serde_json::Value;
use veyrheim_core::ApiResource;
use veyrheim_openapi::{
    SchemaTarget, build_constraint_violation_json_schema, build_hydra_error_json_schema,
    build_resource_json_schema,
};

/// Asserts that `actual` recursively contains every key/value pair specified in `expected_subset`.
///
/// For JSON objects, every key in `expected_subset` must exist in `actual` and match recursively
/// (extra keys on `actual` are ignored). For JSON arrays, every element at index `i` in
/// `expected_subset` must match element `i` in `actual`.
///
/// # Panics
///
/// Panics with the exact JSON Pointer path and both values when any expected value mismatches.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use veyrheim_test::assert_json_contains;
///
/// let actual = json!({
///     "@id": "/books/1",
///     "title": "Dune",
///     "meta": { "pages": 412, "edition": 1 }
/// });
/// assert_json_contains(&actual, &json!({
///     "title": "Dune",
///     "meta": { "pages": 412 }
/// }));
/// ```
pub fn assert_json_contains(actual: &Value, expected_subset: &Value) {
    if let Err(msg) = check_json_contains(actual, expected_subset, "") {
        panic!(
            "assert_json_contains failed: {msg}\n  actual:   {actual}\n  expected: {expected_subset}"
        );
    }
}

fn check_json_contains(actual: &Value, expected: &Value, path: &str) -> Result<(), String> {
    let display_path = if path.is_empty() { "/" } else { path };
    match (actual, expected) {
        (Value::Object(act_map), Value::Object(exp_map)) => {
            for (k, exp_val) in exp_map {
                let child_path = format!("{path}/{k}");
                let Some(act_val) = act_map.get(k) else {
                    return Err(format!("missing expected key at `{child_path}`"));
                };
                check_json_contains(act_val, exp_val, &child_path)?;
            }
            Ok(())
        }
        (Value::Array(act_arr), Value::Array(exp_arr)) => {
            if act_arr.len() < exp_arr.len() {
                return Err(format!(
                    "array at `{display_path}` has length {}, expected at least {}",
                    act_arr.len(),
                    exp_arr.len()
                ));
            }
            for (idx, exp_item) in exp_arr.iter().enumerate() {
                let child_path = format!("{path}/{idx}");
                check_json_contains(&act_arr[idx], exp_item, &child_path)?;
            }
            Ok(())
        }
        (a, e) if a == e => Ok(()),
        (a, e) => Err(format!(
            "mismatch at `{display_path}`: got {a}, expected {e}"
        )),
    }
}

/// Validates `instance` against a JSON Schema Draft 2020-12 document produced by
/// `veyrheim-openapi`, returning all structural violations found.
///
/// Supports `$ref` (local JSON pointers), `type`, `const`, `enum`, `oneOf`, `anyOf`, `allOf`,
/// `required`, `properties`, `additionalProperties`, `items`, `minimum`, and `maximum`.
///
/// # Errors
///
/// Returns `Err(Vec<String>)` listing every schema violation with its JSON Pointer path.
pub fn validate_against_json_schema(instance: &Value, schema: &Value) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    validate_node(instance, schema, schema, "", &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_node(
    instance: &Value,
    schema: &Value,
    root: &Value,
    path: &str,
    errors: &mut Vec<String>,
) {
    let Some(obj) = schema.as_object() else {
        return;
    };

    if let Some(Value::String(ref_str)) = obj.get("$ref")
        && let Some(target) = resolve_local_ref(root, ref_str)
    {
        validate_node(instance, target, root, path, errors);
        return;
    }

    if validate_combinators(instance, obj, root, path, errors) {
        return;
    }

    if let Some(expected_const) = obj.get("const")
        && instance != expected_const
    {
        errors.push(format!(
            "{}: expected const {expected_const}, got {instance}",
            display_ptr(path)
        ));
    }

    if let Some(Value::Array(allowed)) = obj.get("enum")
        && !allowed.iter().any(|candidate| candidate == instance)
    {
        errors.push(format!(
            "{}: value {instance} is not in enum {allowed:?}",
            display_ptr(path)
        ));
    }

    if let Some(type_val) = obj.get("type")
        && !matches_json_type(instance, type_val)
    {
        errors.push(format!(
            "{}: value {instance} does not match schema type {type_val}",
            display_ptr(path)
        ));
        return;
    }

    validate_containers_and_bounds(instance, obj, root, path, errors);
}

fn validate_combinators(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    root: &Value,
    path: &str,
    errors: &mut Vec<String>,
) -> bool {
    if let Some(Value::Array(branches)) = obj.get("oneOf") {
        let matched = branches
            .iter()
            .filter(|branch| {
                let mut branch_errs = Vec::new();
                validate_node(instance, branch, root, path, &mut branch_errs);
                branch_errs.is_empty()
            })
            .count();
        if matched != 1 {
            errors.push(format!(
                "{}: value {instance} matched {matched} `oneOf` branches (expected exactly 1)",
                display_ptr(path)
            ));
        }
        return true;
    }

    if let Some(Value::Array(branches)) = obj.get("anyOf") {
        let matched = branches.iter().any(|branch| {
            let mut branch_errs = Vec::new();
            validate_node(instance, branch, root, path, &mut branch_errs);
            branch_errs.is_empty()
        });
        if !matched {
            errors.push(format!(
                "{}: value {instance} did not satisfy any `anyOf` branch",
                display_ptr(path)
            ));
        }
    }

    if let Some(Value::Array(branches)) = obj.get("allOf") {
        for branch in branches {
            validate_node(instance, branch, root, path, errors);
        }
    }

    false
}

fn validate_containers_and_bounds(
    instance: &Value,
    obj: &serde_json::Map<String, Value>,
    root: &Value,
    path: &str,
    errors: &mut Vec<String>,
) {
    if let Value::Object(inst_map) = instance {
        if let Some(Value::Array(req_list)) = obj.get("required") {
            for req in req_list.iter().filter_map(Value::as_str) {
                if !inst_map.contains_key(req) {
                    errors.push(format!(
                        "{}/{req}: missing required property",
                        if path.is_empty() { "" } else { path }
                    ));
                }
            }
        }
        let props_map = obj.get("properties").and_then(Value::as_object);
        let forbid_extra = obj.get("additionalProperties").and_then(Value::as_bool) == Some(false);
        for (k, v) in inst_map {
            let child_path = format!("{path}/{k}");
            if let Some(prop_schema) = props_map.and_then(|m| m.get(k)) {
                validate_node(v, prop_schema, root, &child_path, errors);
            } else if forbid_extra {
                errors.push(format!("{child_path}: unexpected additional property"));
            }
        }
    }

    if let Value::Array(inst_arr) = instance
        && let Some(item_schema) = obj.get("items")
    {
        for (idx, item) in inst_arr.iter().enumerate() {
            let child_path = format!("{path}/{idx}");
            validate_node(item, item_schema, root, &child_path, errors);
        }
    }

    if let Some(num) = instance.as_f64() {
        if let Some(min) = obj.get("minimum").and_then(Value::as_f64)
            && num < min
        {
            errors.push(format!(
                "{}: value {num} is less than minimum {min}",
                display_ptr(path)
            ));
        }
        if let Some(max) = obj.get("maximum").and_then(Value::as_f64)
            && num > max
        {
            errors.push(format!(
                "{}: value {num} exceeds maximum {max}",
                display_ptr(path)
            ));
        }
    }
}

fn resolve_local_ref<'a>(root: &'a Value, ref_str: &str) -> Option<&'a Value> {
    let pointer = ref_str.strip_prefix("#/")?;
    let mut current = root;
    for segment in pointer.split('/') {
        current = current.get(segment)?;
    }
    Some(current)
}

fn matches_json_type(instance: &Value, schema_type: &Value) -> bool {
    match schema_type {
        Value::String(s) => matches_single_type(instance, s),
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .any(|s| matches_single_type(instance, s)),
        _ => true,
    }
}

fn matches_single_type(instance: &Value, expected: &str) -> bool {
    match expected {
        "null" => instance.is_null(),
        "boolean" => instance.is_boolean(),
        "integer" => instance.is_i64() || instance.is_u64(),
        "number" => instance.is_number(),
        "string" => instance.is_string(),
        "array" => instance.is_array(),
        "object" => instance.is_object(),
        _ => true,
    }
}

fn display_ptr(path: &str) -> &str {
    if path.is_empty() { "/" } else { path }
}

/// Asserts that `body` conforms to the generated JSON-LD item JSON Schema Draft 2020-12 for
/// resource `R`.
///
/// # Panics
///
/// Panics listing every schema violation if `body` does not match `R`'s item schema.
pub fn assert_matches_resource_schema<R: ApiResource>(body: &Value) {
    let schema = build_resource_json_schema(R::METADATA, SchemaTarget::Item);
    if let Err(violations) = validate_against_json_schema(body, &schema) {
        panic!(
            "JSON-LD payload failed `{}` resource schema validation:\n  - {}\n  body: {body}",
            R::METADATA.short_name,
            violations.join("\n  - ")
        );
    }
}

/// Asserts that `body` conforms to the generated `hydra:Collection` JSON Schema Draft 2020-12 for
/// resource `R`.
///
/// # Panics
///
/// Panics listing every schema violation if `body` does not match `R`'s collection schema.
pub fn assert_matches_collection_schema<R: ApiResource>(body: &Value) {
    let schema = build_resource_json_schema(R::METADATA, SchemaTarget::Collection);
    if let Err(violations) = validate_against_json_schema(body, &schema) {
        panic!(
            "JSON-LD payload failed `HydraCollection.{}` schema validation:\n  - {}\n  body: {body}",
            R::METADATA.short_name,
            violations.join("\n  - ")
        );
    }
}

/// Asserts that `body` is a valid `hydra:Collection` with the expected member count and optional
/// `hydra:totalItems`.
///
/// # Panics
///
/// Panics if `@type != "hydra:Collection"`, `hydra:member` length differs, or `hydra:totalItems`
/// differs from `expected_total`.
pub fn assert_hydra_collection(
    body: &Value,
    expected_total: Option<u64>,
    expected_member_count: usize,
) {
    assert_eq!(
        body["@type"], "hydra:Collection",
        "expected `@type: \"hydra:Collection\"`, got {body}"
    );
    let members = body["hydra:member"]
        .as_array()
        .unwrap_or_else(|| panic!("expected `hydra:member` array in {body}"));
    assert_eq!(
        members.len(),
        expected_member_count,
        "unexpected `hydra:member` length in {body}"
    );
    if let Some(total) = expected_total {
        assert_eq!(
            body["hydra:totalItems"].as_u64(),
            Some(total),
            "unexpected `hydra:totalItems` in {body}"
        );
    }
}

/// Asserts that `body` contains a `hydra:view` (`hydra:PartialCollectionView`) matching
/// `expected_subset`.
///
/// # Panics
///
/// Panics if `hydra:view` is missing, has an unexpected `@type`, or does not contain
/// `expected_subset`.
pub fn assert_hydra_view(body: &Value, expected_subset: &Value) {
    let view = &body["hydra:view"];
    assert!(
        view.is_object(),
        "expected `hydra:view` object in collection response, got {body}"
    );
    assert_eq!(
        view["@type"], "hydra:PartialCollectionView",
        "expected `@type: \"hydra:PartialCollectionView\"`, got {view}"
    );
    assert_json_contains(view, expected_subset);
}

/// Asserts that `body` conforms to the `HydraError` JSON Schema and carries `expected_status`.
///
/// # Panics
///
/// Panics if schema validation fails or `status != expected_status`.
pub fn assert_hydra_error(body: &Value, expected_status: u16) {
    let schema = build_hydra_error_json_schema();
    if let Err(violations) = validate_against_json_schema(body, &schema) {
        panic!(
            "JSON-LD payload failed `HydraError` schema validation:\n  - {}\n  body: {body}",
            violations.join("\n  - ")
        );
    }
    assert_eq!(
        body["status"].as_u64(),
        Some(u64::from(expected_status)),
        "expected error status {expected_status}, got {body}"
    );
}

/// Asserts that `body` conforms to the `422` `ConstraintViolation` JSON Schema and contains at
/// least one violation on `expected_property_path`.
///
/// # Panics
///
/// Panics if schema validation fails or no violation matches `expected_property_path`.
pub fn assert_constraint_violation(body: &Value, expected_property_path: &str) {
    let schema = build_constraint_violation_json_schema();
    if let Err(violations) = validate_against_json_schema(body, &schema) {
        panic!(
            "JSON-LD payload failed `ConstraintViolation` schema validation:\n  - {}\n  body: {body}",
            violations.join("\n  - ")
        );
    }
    let violations = body["violations"]
        .as_array()
        .unwrap_or_else(|| panic!("expected `violations` array in {body}"));
    assert!(
        violations
            .iter()
            .any(|v| v["propertyPath"].as_str() == Some(expected_property_path)),
        "expected violation on propertyPath `{expected_property_path}`, got {violations:?}"
    );
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn json_contains_matches_nested_objects_and_arrays() {
        let actual = json!({
            "@context": "/contexts/Book",
            "@id": "/books/1",
            "title": "Dune",
            "tags": ["sci-fi", "classic"],
            "author": { "@id": "/authors/1", "name": "Frank Herbert" }
        });
        assert_json_contains(
            &actual,
            &json!({
                "title": "Dune",
                "tags": ["sci-fi"],
                "author": { "name": "Frank Herbert" }
            }),
        );
    }

    #[test]
    #[should_panic(expected = "missing expected key at `/author/country`")]
    fn json_contains_panics_with_pointer_on_missing_key() {
        let actual = json!({ "author": { "name": "Frank" } });
        assert_json_contains(&actual, &json!({ "author": { "country": "US" } }));
    }

    #[test]
    #[should_panic(expected = "mismatch at `/tags/1`")]
    fn json_contains_panics_with_pointer_on_array_mismatch() {
        let actual = json!({ "tags": ["a", "b"] });
        assert_json_contains(&actual, &json!({ "tags": ["a", "c"] }));
    }

    #[test]
    fn schema_validation_rejects_bad_types_and_extra_props() {
        let schema = json!({
            "type": "object",
            "required": ["name", "count"],
            "additionalProperties": false,
            "properties": {
                "name": { "type": "string" },
                "count": { "type": "integer", "minimum": 1, "maximum": 10 }
            }
        });
        assert!(validate_against_json_schema(&json!({"name": "ok", "count": 5}), &schema).is_ok());

        let errs =
            validate_against_json_schema(&json!({"name": 42, "count": 99, "extra": true}), &schema)
                .unwrap_err();
        assert_eq!(errs.len(), 3);
    }

    #[test]
    fn schema_validation_handles_refs_combinators_const_enum_items_and_union_types() {
        let schema = json!({
            "$defs": {
                "Tag": { "type": "string", "enum": ["rust", "hydra"] }
            },
            "type": "object",
            "properties": {
                "kind": { "const": "Book" },
                "subtitle": { "type": ["string", "null"] },
                "tags": { "type": "array", "items": { "$ref": "#/$defs/Tag" } },
                "one": { "oneOf": [{ "type": "integer", "minimum": 1 }, { "type": "integer", "maximum": 10 }] },
                "any": { "anyOf": [{ "type": "string" }, { "type": "boolean" }] },
                "all": { "allOf": [{ "type": "integer", "minimum": 1 }, { "type": "integer", "maximum": 5 }] }
            }
        });

        let valid = json!({
            "kind": "Book",
            "subtitle": null,
            "tags": ["rust", "hydra"],
            "one": 20,
            "any": true,
            "all": 3
        });
        assert!(validate_against_json_schema(&valid, &schema).is_ok());
        assert!(validate_against_json_schema(&json!({ "subtitle": "A novel" }), &schema).is_ok());

        let invalid = json!({
            "kind": "Author",
            "subtitle": 42,
            "tags": ["unknown"],
            "one": 5,
            "any": 123,
            "all": 10
        });
        let errs = validate_against_json_schema(&invalid, &schema).unwrap_err();
        assert_eq!(errs.len(), 6);

        let one_of_zero =
            validate_against_json_schema(&json!({ "one": "nope" }), &schema).unwrap_err();
        assert!(one_of_zero[0].contains("matched 0 `oneOf` branches"));
    }
}

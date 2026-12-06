//! Compile-time validation for parsed `#[derive(ApiResource)]` declarations.

use std::collections::HashSet;

use syn::spanned::Spanned;

use crate::parse::{OpKind, ParsedOperation, ParsedResource};

/// Validated resource ready for code generation.
pub struct ValidatedResource<'a> {
    pub parsed: &'a ParsedResource,
    pub base_path: &'a str,
    pub identifier_index: usize,
}

pub fn validate_resource(parsed: &ParsedResource) -> syn::Result<ValidatedResource<'_>> {
    let mut errors: Vec<syn::Error> = Vec::new();

    let base_path = if let Some((path, span)) = &parsed.base_path {
        if !path.starts_with('/') {
            errors.push(syn::Error::new(
                *span,
                "`#[api(path = \"...\")]` must start with `/` (for example `path = \"/books\"`)",
            ));
        }
        path.as_str()
    } else {
        errors.push(syn::Error::new(
            parsed.struct_ident.span(),
            "`#[derive(ApiResource)]` requires `#[api(path = \"/...\")]`",
        ));
        ""
    };

    validate_pagination(parsed, &mut errors);
    validate_default_order(parsed, &mut errors);
    validate_related_filters(parsed, &mut errors);
    let identifier_index = validate_identifier(parsed, &mut errors);
    validate_operations(parsed, &mut errors);

    if let Some(combined) = errors.into_iter().reduce(|mut acc, err| {
        acc.combine(err);
        acc
    }) {
        return Err(combined);
    }

    Ok(ValidatedResource {
        parsed,
        base_path,
        identifier_index,
    })
}

fn validate_pagination(parsed: &ParsedResource, errors: &mut Vec<syn::Error>) {
    if parsed.pagination.items_per_page == 0 {
        errors.push(syn::Error::new(
            parsed.struct_ident.span(),
            "`pagination(items_per_page = ...)` must be greater than 0",
        ));
    }

    if parsed.pagination.max_items_per_page < parsed.pagination.items_per_page {
        errors.push(syn::Error::new(
            parsed.struct_ident.span(),
            "`pagination(max_items_per_page = ...)` must be greater than or equal to `items_per_page`",
        ));
    }
}

fn validate_default_order(parsed: &ParsedResource, errors: &mut Vec<syn::Error>) {
    for (field_name, _, span) in &parsed.default_order {
        let found = parsed
            .fields
            .iter()
            .find(|f| f.ident == field_name.as_str());
        match found {
            None => errors.push(syn::Error::new(
                *span,
                format!("`order({field_name} = ...)` references unknown field `{field_name}`"),
            )),
            Some(f) if !f.sortable => errors.push(syn::Error::new(
                *span,
                format!(
                    "`order({field_name} = ...)` requires `#[api(sortable)]` on field `{field_name}`"
                ),
            )),
            Some(_) => {}
        }
    }
}

fn validate_related_filters(parsed: &ParsedResource, errors: &mut Vec<syn::Error>) {
    for rel in &parsed.related_filters {
        if rel.path.is_empty()
            || !rel.path.contains('.')
            || rel.path.starts_with('.')
            || rel.path.ends_with('.')
        {
            errors.push(syn::Error::new(
                rel.span,
                "`related_filter(path = \"...\")` must be a dotted property path such as `\"author.name\"`",
            ));
        }
    }
}

fn validate_identifier(parsed: &ParsedResource, errors: &mut Vec<syn::Error>) -> usize {
    let id_indices: Vec<usize> = parsed
        .fields
        .iter()
        .enumerate()
        .filter_map(|(idx, field)| field.identifier.then_some(idx))
        .collect();

    match id_indices.as_slice() {
        [idx] => *idx,
        [] => {
            errors.push(syn::Error::new(
                parsed.struct_ident.span(),
                "`#[derive(ApiResource)]` requires one field marked with `#[api(identifier)]`",
            ));
            0
        }
        [_, second, ..] => {
            let span = parsed.fields[*second]
                .identifier_span
                .unwrap_or_else(|| parsed.fields[*second].ident.span());
            errors.push(syn::Error::new(
                span,
                "multiple `#[api(identifier)]` fields are not yet supported; declare a single identifier field",
            ));
            id_indices[0]
        }
    }
}

fn validate_operations(parsed: &ParsedResource, errors: &mut Vec<syn::Error>) {
    if parsed.operations.is_empty() {
        errors.push(syn::Error::new(
            parsed.struct_ident.span(),
            "`#[derive(ApiResource)]` requires at least one operation inside `#[api(operations(...))]`",
        ));
    }

    let mut seen_ops = HashSet::new();
    let mut seen_subresource_paths = HashSet::new();
    let mut seen_custom_routes = HashSet::new();

    for op in &parsed.operations {
        match op.kind {
            OpKind::Subresource => {
                if let Some((path, span)) = &op.subresource_path
                    && !seen_subresource_paths.insert(path.as_str())
                {
                    errors.push(syn::Error::new(
                        *span,
                        format!("duplicate subresource path `{path}`"),
                    ));
                }
            }
            OpKind::Custom => {
                if let Some((path, span)) = &op.subresource_path {
                    let method = op
                        .custom_method
                        .as_ref()
                        .map_or("GET", |(m, _)| m.as_str())
                        .to_ascii_uppercase();
                    if !seen_custom_routes.insert((method.clone(), path.clone())) {
                        errors.push(syn::Error::new(
                            *span,
                            format!("duplicate custom operation `{method} {path}`"),
                        ));
                    }
                }
            }
            _ => {
                if !seen_ops.insert(op.kind) {
                    errors.push(syn::Error::new(
                        op.span,
                        format!("duplicate `{}` operation declaration", op.kind.as_str()),
                    ));
                }
            }
        }
        validate_operation(op, errors);
    }
}

fn validate_operation(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    match op.kind {
        OpKind::Get | OpKind::GetCollection => {
            require_provider(op, errors, false);
            forbid_processor(op, errors);
        }
        OpKind::Subresource => {
            require_provider(op, errors, false);
            forbid_processor(op, errors);
            validate_subresource(op, errors);
        }
        OpKind::Post => {
            if let Some(prov_ty) = &op.provider {
                errors.push(syn::Error::new(
                    prov_ty.attr_span,
                    "operation `post` does not accept a `provider`; declare only `processor = <Type>`",
                ));
            }
            require_processor(op, errors);
        }
        OpKind::Put | OpKind::Patch | OpKind::Delete => {
            require_provider(op, errors, true);
            require_processor(op, errors);
        }
        OpKind::Custom => {
            validate_custom_operation(op, errors);
        }
    }

    if let Some((code, span)) = op.status_code
        && !(100..=599).contains(&code)
    {
        errors.push(syn::Error::new(
            span,
            format!("invalid HTTP status code `{code}`; expected a value between 100 and 599"),
        ));
    }

    if let Some(prov) = &op.provider
        && matches!(prov.ty, syn::Type::Tuple(ref t) if t.elems.is_empty())
    {
        errors.push(syn::Error::new(
            prov.ty.span(),
            "`provider` must be a concrete struct type implementing the provider trait",
        ));
    }
    if let Some(proc_ty) = &op.processor
        && matches!(proc_ty.ty, syn::Type::Tuple(ref t) if t.elems.is_empty())
    {
        errors.push(syn::Error::new(
            proc_ty.ty.span(),
            "`processor` must be a concrete struct type implementing `Processor`",
        ));
    }
}

fn require_provider(op: &ParsedOperation, errors: &mut Vec<syn::Error>, for_write: bool) {
    if op.provider.is_none() {
        let suffix = if for_write {
            " to load the current resource"
        } else {
            ""
        };
        errors.push(syn::Error::new(
            op.span,
            format!(
                "operation `{}` requires a `provider = <Type>` declaration{suffix}",
                op.kind.as_str()
            ),
        ));
    }
}

fn require_processor(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    if op.processor.is_none() {
        errors.push(syn::Error::new(
            op.span,
            format!(
                "operation `{}` requires a `processor = <Type>` declaration",
                op.kind.as_str()
            ),
        ));
    }
}

fn forbid_processor(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    if let Some(proc_ty) = &op.processor {
        errors.push(syn::Error::new(
            proc_ty.attr_span,
            format!(
                "operation `{}` does not accept a `processor`; remove `processor = ...`",
                op.kind.as_str()
            ),
        ));
    }
}

fn validate_custom_operation(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    match &op.subresource_path {
        Some((path, span)) if !path.starts_with('/') => {
            errors.push(syn::Error::new(
                *span,
                "`custom(path = \"...\")` must start with `/`",
            ));
        }
        None => {
            errors.push(syn::Error::new(
                op.span,
                "`custom(...)` requires `path = \"/...\"`",
            ));
        }
        Some(_) => {}
    }

    if let Some((method, span)) = &op.custom_method {
        let upper = method.to_ascii_uppercase();
        if !matches!(upper.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
            errors.push(syn::Error::new(
                *span,
                format!(
                    "unsupported HTTP method `{method}` on `custom(...)`; expected one of: \
                     `GET`, `POST`, `PUT`, `PATCH`, `DELETE`"
                ),
            ));
        }
    }

    if op.provider.is_none() && op.processor.is_none() {
        errors.push(syn::Error::new(
            op.span,
            "`custom(...)` requires at least `provider = <Type>` or `processor = <Type>`",
        ));
    }
}

fn validate_subresource(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    let Some((path, span)) = &op.subresource_path else {
        errors.push(syn::Error::new(
            op.span,
            "`subresource(...)` requires `path = \"/parents/{parent_id}/children\"`",
        ));
        return;
    };
    if !path.starts_with('/') {
        errors.push(syn::Error::new(
            *span,
            "`subresource(path = \"...\")` must start with `/`",
        ));
    }
    if op.uri_variables.is_empty() {
        errors.push(syn::Error::new(
            op.span,
            "`subresource(...)` requires `uri_variables(parent_id: Type, ...)`",
        ));
    }
    for var in &op.uri_variables {
        let placeholder = format!("{{{}}}", var.ident);
        if !path.contains(&placeholder) {
            errors.push(syn::Error::new(
                var.ident.span(),
                format!(
                    "URI variable `{}` is not present in subresource path `{path}`",
                    var.ident
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_resource;

    fn parse_and_validate(src: &str) -> syn::Result<()> {
        let input: syn::DeriveInput = syn::parse_str(src)?;
        let parsed = parse_resource(&input)?;
        validate_resource(&parsed).map(|_| ())
    }

    #[test]
    fn accepts_valid_resource_with_crud_filters_and_custom_op() {
        let src = r#"
            #[api(
                path = "/books",
                pagination(items_per_page = 20, max_items_per_page = 100),
                order(title = "asc"),
                related_filter(path = "author.name", kind = "search", strategy = "partial"),
                operations(
                    get(provider = BookProvider),
                    get_collection(provider = BookProvider),
                    post(processor = BookProcessor),
                    put(provider = BookProvider, processor = BookProcessor),
                    patch(provider = BookProvider, processor = BookProcessor),
                    delete(provider = BookProvider, processor = BookProcessor),
                    custom(path = "/books/{id}/publish", method = "POST", processor = PublishProc, status = 202),
                ),
            )]
            pub struct Book {
                #[api(identifier)]
                pub id: i32,
                #[api(sortable, filter(search = "partial"))]
                pub title: String,
            }
        "#;
        parse_and_validate(src).expect("valid resource should pass validation");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn rejects_invalid_paths_pagination_order_identifiers_and_operations() {
        let cases: &[(&str, &str)] = &[
            (
                "#[api(operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }",
                "requires `#[api(path",
            ),
            (
                r#"#[api(path = "books", operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "must start with `/`",
            ),
            (
                r#"#[api(path = "/a", pagination(items_per_page = 0), operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "must be greater than 0",
            ),
            (
                r#"#[api(path = "/a", pagination(items_per_page = 50, max_items_per_page = 10), operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "greater than or equal to `items_per_page`",
            ),
            (
                r#"#[api(path = "/a", order(missing = "asc"), operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "references unknown field `missing`",
            ),
            (
                r#"#[api(path = "/a", order(title = "asc"), operations(get(provider = P)))] struct A { #[api(identifier)] id: i32, title: String }"#,
                "requires `#[api(sortable)]`",
            ),
            (
                r#"#[api(path = "/a", related_filter(path = "nodot"), operations(get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "must be a dotted property path",
            ),
            (
                r#"#[api(path = "/a", operations(get(provider = P)))] struct A { id: i32 }"#,
                "requires one field marked with `#[api(identifier)]`",
            ),
            (
                r#"#[api(path = "/a", operations(get(provider = P)))] struct A { #[api(identifier)] a: i32, #[api(identifier)] b: i32 }"#,
                "multiple `#[api(identifier)]` fields",
            ),
            (
                r#"#[api(path = "/a")] struct A { #[api(identifier)] id: i32 }"#,
                "requires at least one operation",
            ),
            (
                r#"#[api(path = "/a", operations(get(provider = P), get(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "duplicate `get` operation",
            ),
            (
                r#"#[api(path = "/a", operations(
                    subresource(path = "/p/{pid}/a", provider = P, uri_variables(pid: i32)),
                    subresource(path = "/p/{pid}/a", provider = P, uri_variables(pid: i32)),
                ))] struct A { #[api(identifier)] id: i32 }"#,
                "duplicate subresource path",
            ),
            (
                r#"#[api(path = "/a", operations(
                    custom(path = "/a/x", method = "POST", processor = Pr),
                    custom(path = "/a/x", method = "post", processor = Pr),
                ))] struct A { #[api(identifier)] id: i32 }"#,
                "duplicate custom operation",
            ),
            (
                r#"#[api(path = "/a", operations(get(processor = Pr)))] struct A { #[api(identifier)] id: i32 }"#,
                "requires a `provider = <Type>`",
            ),
            (
                r#"#[api(path = "/a", operations(post(provider = P, processor = Pr)))] struct A { #[api(identifier)] id: i32 }"#,
                "does not accept a `provider`",
            ),
            (
                r#"#[api(path = "/a", operations(post()))] struct A { #[api(identifier)] id: i32 }"#,
                "requires a `processor = <Type>`",
            ),
            (
                r#"#[api(path = "/a", operations(put()))] struct A { #[api(identifier)] id: i32 }"#,
                "to load the current resource",
            ),
            (
                r#"#[api(path = "/a", operations(get(provider = ())))] struct A { #[api(identifier)] id: i32 }"#,
                "`provider` must be a concrete struct type",
            ),
            (
                r#"#[api(path = "/a", operations(post(processor = ())))] struct A { #[api(identifier)] id: i32 }"#,
                "`processor` must be a concrete struct type",
            ),
            (
                r#"#[api(path = "/a", operations(custom(method = "BREW", status = 999)))] struct A { #[api(identifier)] id: i32 }"#,
                "requires `path = \"/...\"`",
            ),
            (
                r#"#[api(path = "/a", operations(custom(path = "no-slash", method = "BREW", status = 999)))] struct A { #[api(identifier)] id: i32 }"#,
                "must start with `/`",
            ),
            (
                r#"#[api(path = "/a", operations(subresource(provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "`subresource(...)` requires `path",
            ),
            (
                r#"#[api(path = "/a", operations(subresource(path = "no-slash", provider = P)))] struct A { #[api(identifier)] id: i32 }"#,
                "`subresource(path = \"...\")` must start with `/`",
            ),
            (
                r#"#[api(path = "/a", operations(subresource(path = "/p/{pid}/a", provider = P, uri_variables(other_id: i32))))] struct A { #[api(identifier)] id: i32 }"#,
                "URI variable `other_id` is not present",
            ),
        ];

        for (idx, (src, expected_msg)) in cases.iter().enumerate() {
            let err = parse_and_validate(src)
                .expect_err(&format!("case {idx} should have failed validation"));
            let msg = err.to_string();
            assert!(
                msg.contains(expected_msg),
                "case {idx}: expected `{expected_msg}` in `{msg}`"
            );
        }
    }
}

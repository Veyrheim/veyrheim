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

    let id_indices: Vec<usize> = parsed
        .fields
        .iter()
        .enumerate()
        .filter_map(|(idx, field)| field.identifier.then_some(idx))
        .collect();

    let identifier_index = match id_indices.as_slice() {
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
                "multiple `#[api(identifier)]` fields are not yet supported in Phase 1; \
                 declare a single identifier field",
            ));
            id_indices[0]
        }
    };

    if parsed.operations.is_empty() {
        errors.push(syn::Error::new(
            parsed.struct_ident.span(),
            "`#[derive(ApiResource)]` requires at least one operation inside `#[api(operations(...))]`",
        ));
    }

    let mut seen_ops = HashSet::new();
    for op in &parsed.operations {
        if !seen_ops.insert(op.kind) {
            errors.push(syn::Error::new(
                op.span,
                format!("duplicate `{}` operation declaration", op.kind.as_str()),
            ));
        }
        validate_operation(op, &mut errors);
    }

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

fn validate_operation(op: &ParsedOperation, errors: &mut Vec<syn::Error>) {
    match op.kind {
        OpKind::Get | OpKind::GetCollection => {
            if op.provider.is_none() {
                errors.push(syn::Error::new(
                    op.span,
                    format!(
                        "operation `{}` requires a `provider = <Type>` declaration",
                        op.kind.as_str()
                    ),
                ));
            }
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
        OpKind::Post => {
            if let Some(prov_ty) = &op.provider {
                errors.push(syn::Error::new(
                    prov_ty.attr_span,
                    "operation `post` does not accept a `provider`; declare only `processor = <Type>`",
                ));
            }
            if op.processor.is_none() {
                errors.push(syn::Error::new(
                    op.span,
                    "operation `post` requires a `processor = <Type>` declaration",
                ));
            }
        }
        OpKind::Patch | OpKind::Delete => {
            if op.provider.is_none() {
                errors.push(syn::Error::new(
                    op.span,
                    format!(
                        "operation `{}` requires a `provider = <Type>` declaration to load the current resource",
                        op.kind.as_str()
                    ),
                ));
            }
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
    }

    // Verify no unit/never types accidentally passed as provider/processor.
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

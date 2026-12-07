//! Shared AST inspection and helper utilities for Veyrheim attribute macros.

use std::collections::HashSet;

use syn::{Attribute, Field, Fields, Path, Token, punctuated::Punctuated};

/// Collects the last path segment identifier of every trait listed in existing `#[derive(...)]`
/// attributes on an item so attribute macros never emit duplicate derives.
pub fn existing_derive_names(attrs: &[Attribute]) -> HashSet<String> {
    let mut names = HashSet::new();
    for attr in attrs {
        if !attr.path().is_ident("derive") {
            continue;
        }
        let Ok(paths) = attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)
        else {
            continue;
        };
        for path in paths {
            if let Some(last) = path.segments.last() {
                names.insert(last.ident.to_string());
            }
        }
    }
    names
}

/// Returns `true` if `attrs` or any field in `fields` carries a `#[garde(...)]` attribute.
pub fn has_any_garde_attr(attrs: &[Attribute], fields: &Fields) -> bool {
    if attrs.iter().any(|a| a.path().is_ident("garde")) {
        return true;
    }
    fields
        .iter()
        .any(|f| f.attrs.iter().any(|a| a.path().is_ident("garde")))
}

/// Returns `true` if `attrs` already contains `#[garde(allow_unvalidated)]`.
pub fn has_garde_allow_unvalidated(attrs: &[Attribute]) -> bool {
    let mut found = false;
    for attr in attrs {
        if !attr.path().is_ident("garde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("allow_unvalidated") {
                found = true;
            } else {
                let _ = skip_meta_value(&meta);
            }
            Ok(())
        });
    }
    found
}

/// Returns `true` if `attrs` already contains `#[serde(crate = ...)]`.
pub fn has_serde_crate_attr(attrs: &[Attribute]) -> bool {
    let mut found = false;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("crate") {
                found = true;
            }
            let _ = skip_meta_value(&meta);
            Ok(())
        });
    }
    found
}

/// Returns `true` if `field` has an `#[api(... identifier ...)]` marker.
pub fn field_has_api_identifier(field: &Field) -> bool {
    let mut found = false;
    for attr in &field.attrs {
        if !attr.path().is_ident("api") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("identifier") {
                found = true;
            }
            let _ = skip_meta_value(&meta);
            Ok(())
        });
    }
    found
}

/// Skips any `= ...` or `(...)` payload following a nested meta key.
pub fn skip_meta_value(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(Token![=]) {
        let _ = meta
            .value()
            .and_then(syn::parse::ParseBuffer::parse::<proc_macro2::TokenStream>);
    } else if meta.input.peek(syn::token::Paren) {
        let content;
        let _ = syn::parenthesized!(content in meta.input);
        let _ = content.parse::<proc_macro2::TokenStream>();
    }
    Ok(())
}

/// Converts a `PascalCase` identifier (such as `ProductVariant`) into a default kebab-case plural
/// path segment (such as `"/product-variants"`).
pub fn default_resource_path(ident: &str) -> String {
    let mut kebab = String::with_capacity(ident.len() + 6);
    for (idx, ch) in ident.chars().enumerate() {
        if ch.is_uppercase() {
            if idx > 0 {
                kebab.push('-');
            }
            for lower in ch.to_lowercase() {
                kebab.push(lower);
            }
        } else if ch == '_' {
            kebab.push('-');
        } else {
            kebab.push(ch);
        }
    }
    format!("/{}", pluralize_kebab(&kebab))
}

fn pluralize_kebab(word: &str) -> String {
    if word.ends_with('s')
        || word.ends_with('x')
        || word.ends_with('z')
        || word.ends_with("ch")
        || word.ends_with("sh")
    {
        format!("{word}es")
    } else if word.ends_with('y')
        && !word.ends_with("ay")
        && !word.ends_with("ey")
        && !word.ends_with("oy")
        && !word.ends_with("uy")
    {
        format!("{}ies", &word[..word.len() - 1])
    } else {
        format!("{word}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_struct_names_to_kebab_plural_paths() {
        assert_eq!(default_resource_path("Product"), "/products");
        assert_eq!(default_resource_path("Category"), "/categories");
        assert_eq!(default_resource_path("Address"), "/addresses");
        assert_eq!(default_resource_path("ProductVariant"), "/product-variants");
        assert_eq!(default_resource_path("OrderStatus"), "/order-statuses");
    }
}

//! Implementation of the `#[veyrheim::api_resource(...)]` attribute macro.
//!
//! Eliminates repetitive `#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]`,
//! `#[garde(allow_unvalidated)]`, `short_name`, and `OrmProvider`/`OrmProcessor` boilerplate by
//! rewriting the annotated struct or enum before `#[derive(ApiResource)]` expands.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::quote;
use syn::spanned::Spanned;
use syn::{Ident, Item, LitBool, LitStr, Path, Token, parse_quote};

use crate::attr_helpers::{
    default_resource_path, existing_derive_names, field_has_api_identifier, has_any_garde_attr,
    has_garde_allow_unvalidated,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum OrmShorthand {
    None,
    Crud,
    ReadOnly,
}

#[allow(clippy::struct_excessive_bools)]
struct ResourceAttrArgs {
    forwarded: Vec<TokenStream>,
    has_path: bool,
    has_provider: bool,
    has_processor: bool,
    explicit_validate: bool,
    orm: OrmShorthand,
    uses_custom_crate: bool,
}

/// Splits a comma-separated attribute token list into top-level entries while preserving arbitrary
/// values such as `provider = OrmProvider<Product>`, `types = ["..."]`, and `operations(...)`.
fn split_top_level_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let mut entries = Vec::new();
    let mut current: Vec<TokenTree> = Vec::new();

    for tt in tokens {
        if matches!(&tt, TokenTree::Punct(p) if p.as_char() == ',') {
            if !current.is_empty() {
                entries.push(current.into_iter().collect());
                current = Vec::new();
            }
        } else {
            current.push(tt);
        }
    }
    if !current.is_empty() {
        entries.push(current.into_iter().collect());
    }
    entries
}

fn parse_resource_attr_args(tokens: TokenStream) -> syn::Result<ResourceAttrArgs> {
    let entries = split_top_level_commas(tokens);
    let mut forwarded = Vec::with_capacity(entries.len());
    let mut has_path = false;
    let mut has_provider = false;
    let mut has_processor = false;
    let mut explicit_validate = false;
    let mut orm = OrmShorthand::None;
    let mut uses_custom_crate = false;

    for entry in entries {
        let mut iter = entry.clone().into_iter();
        let Some(first) = iter.next() else {
            continue;
        };
        let key_name = if let TokenTree::Ident(ident) = &first {
            ident.to_string()
        } else {
            forwarded.push(entry);
            continue;
        };

        match key_name.as_str() {
            "orm" => {
                let rest: TokenStream = iter.collect();
                orm = parse_orm_rest(rest, first.span())?;
            }
            "path" => {
                has_path = true;
                forwarded.push(entry);
            }
            "provider" => {
                has_provider = true;
                forwarded.push(entry);
            }
            "processor" => {
                has_processor = true;
                forwarded.push(entry);
            }
            "validate" => {
                let rest: TokenStream = iter.collect();
                explicit_validate = parse_validate_flag(rest)?;
                forwarded.push(entry);
            }
            "crate" => {
                uses_custom_crate = true;
                forwarded.push(entry);
            }
            _ => forwarded.push(entry),
        }
    }

    Ok(ResourceAttrArgs {
        forwarded,
        has_path,
        has_provider,
        has_processor,
        explicit_validate,
        orm,
        uses_custom_crate,
    })
}

fn parse_validate_flag(rest: TokenStream) -> syn::Result<bool> {
    if rest.is_empty() {
        return Ok(true);
    }
    syn::parse::Parser::parse2(
        |input: syn::parse::ParseStream<'_>| {
            let _eq: Token![=] = input.parse()?;
            let lit: LitBool = input.parse()?;
            Ok(lit.value)
        },
        rest,
    )
}

fn parse_orm_rest(rest: TokenStream, key_span: Span) -> syn::Result<OrmShorthand> {
    if rest.is_empty() {
        return Ok(OrmShorthand::Crud);
    }
    syn::parse::Parser::parse2(
        |input: syn::parse::ParseStream<'_>| {
            if input.peek(Token![=]) {
                let _eq: Token![=] = input.parse()?;
                let lit: LitStr = input.parse()?;
                match lit.value().as_str() {
                    "crud" | "full" => Ok(OrmShorthand::Crud),
                    "read" | "read_only" | "readonly" => Ok(OrmShorthand::ReadOnly),
                    other => Err(syn::Error::new(
                        lit.span(),
                        format!("unknown `orm` mode `{other}`; expected `\"crud\"` or `\"read\"`"),
                    )),
                }
            } else if input.peek(syn::token::Paren) {
                let content;
                syn::parenthesized!(content in input);
                let mode: Ident = content.parse()?;
                match mode.to_string().as_str() {
                    "crud" | "full" => Ok(OrmShorthand::Crud),
                    "read" | "read_only" | "readonly" => Ok(OrmShorthand::ReadOnly),
                    other => Err(syn::Error::new(
                        mode.span(),
                        format!("unknown `orm(...)` mode `{other}`; expected `crud` or `read`"),
                    )),
                }
            } else {
                Err(syn::Error::new(
                    key_span,
                    "expected `orm`, `orm = \"crud\"`, `orm = \"read\"`, `orm(crud)`, or `orm(read)`",
                ))
            }
        },
        rest,
    )
}

pub fn expand_api_resource_attr(
    args_tokens: TokenStream,
    item_tokens: TokenStream,
) -> syn::Result<TokenStream> {
    let args = parse_resource_attr_args(args_tokens)?;
    let item: Item = syn::parse2(item_tokens)?;

    match item {
        Item::Struct(item_struct) => Ok(expand_struct_resource(args, item_struct)),
        Item::Enum(item_enum) => expand_enum_resource(args, item_enum),
        other => Err(syn::Error::new(
            other.span(),
            "`#[api_resource]` can only be applied to a `struct` or unit-variant `enum`",
        )),
    }
}

fn expand_struct_resource(
    mut args: ResourceAttrArgs,
    mut item_struct: syn::ItemStruct,
) -> TokenStream {
    let ident = item_struct.ident.clone();
    if !args.has_path {
        let inferred = default_resource_path(&ident.to_string());
        args.forwarded.push(quote!(path = #inferred));
    }
    apply_orm_shorthand(&mut args, &ident);

    let existing = existing_derive_names(&item_struct.attrs);
    let mut derives: Vec<Path> = Vec::new();
    if !existing.contains("Debug") {
        derives.push(parse_quote!(::core::fmt::Debug));
    }
    if !existing.contains("Clone") {
        derives.push(parse_quote!(::core::clone::Clone));
    }
    if !existing.contains("Default") {
        derives.push(parse_quote!(::core::default::Default));
    }

    let needs_garde =
        args.explicit_validate || has_any_garde_attr(&item_struct.attrs, &item_struct.fields);
    if needs_garde && !existing.contains("Validate") {
        derives.push(parse_quote!(::veyrheim::garde::Validate));
    }
    if !existing.contains("ApiResource") {
        if args.uses_custom_crate {
            derives.push(parse_quote!(ApiResource));
        } else {
            derives.push(parse_quote!(::veyrheim::ApiResource));
        }
    }

    let has_explicit_id = item_struct.fields.iter().any(field_has_api_identifier);
    if !has_explicit_id {
        for field in &mut item_struct.fields {
            if field.ident.as_ref().is_some_and(|i| i == "id") {
                field.attrs.push(parse_quote!(#[api(read, identifier)]));
                break;
            }
        }
    }

    if !derives.is_empty() {
        item_struct
            .attrs
            .push(parse_quote!(#[derive(#(#derives),*)]));
    }
    if needs_garde && !has_garde_allow_unvalidated(&item_struct.attrs) {
        item_struct
            .attrs
            .push(parse_quote!(#[garde(allow_unvalidated)]));
    }
    let forwarded = &args.forwarded;
    if !forwarded.is_empty() {
        item_struct
            .attrs
            .push(parse_quote!(#[api(#(#forwarded),*)]));
    }

    quote!(#item_struct)
}

fn expand_enum_resource(
    mut args: ResourceAttrArgs,
    mut item_enum: syn::ItemEnum,
) -> syn::Result<TokenStream> {
    let ident = item_enum.ident.clone();
    if args.orm != OrmShorthand::None {
        return Err(syn::Error::new(
            ident.span(),
            "`orm` shorthand is not supported on enum resources; enums use built-in in-memory providers",
        ));
    }
    if !args.has_path {
        let inferred = default_resource_path(&ident.to_string());
        args.forwarded.push(quote!(path = #inferred));
    }

    let existing = existing_derive_names(&item_enum.attrs);
    let mut derives: Vec<Path> = Vec::new();
    for (name, path) in [
        ("Debug", parse_quote!(::core::fmt::Debug)),
        ("Clone", parse_quote!(::core::clone::Clone)),
        ("Copy", parse_quote!(::core::marker::Copy)),
        ("PartialEq", parse_quote!(::core::cmp::PartialEq)),
        ("Eq", parse_quote!(::core::cmp::Eq)),
    ] {
        if !existing.contains(name) {
            derives.push(path);
        }
    }
    if !existing.contains("ApiResource") {
        if args.uses_custom_crate {
            derives.push(parse_quote!(ApiResource));
        } else {
            derives.push(parse_quote!(::veyrheim::ApiResource));
        }
    }

    if !derives.is_empty() {
        item_enum.attrs.push(parse_quote!(#[derive(#(#derives),*)]));
    }
    let forwarded = &args.forwarded;
    if !forwarded.is_empty() {
        item_enum.attrs.push(parse_quote!(#[api(#(#forwarded),*)]));
    }

    Ok(quote!(#item_enum))
}

fn apply_orm_shorthand(args: &mut ResourceAttrArgs, ident: &Ident) {
    match args.orm {
        OrmShorthand::None => {}
        OrmShorthand::ReadOnly => {
            if !args.has_provider {
                args.forwarded
                    .push(quote!(provider = ::veyrheim::orm::OrmProvider<#ident>));
            }
        }
        OrmShorthand::Crud => {
            if !args.has_provider {
                args.forwarded
                    .push(quote!(provider = ::veyrheim::orm::OrmProvider<#ident>));
            }
            if !args.has_processor {
                args.forwarded
                    .push(quote!(processor = ::veyrheim::orm::OrmProcessor<#ident>));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_struct_with_implied_derives_garde_and_orm() {
        let out = expand_api_resource_attr(
            quote!(
                path = "/api/categories",
                types = ["https://schema.org/CategoryCode"],
                orm,
                tag = "Catalog",
                operations(get, post)
            ),
            quote! {
                pub struct Category {
                    pub id: Uuid,
                    #[api(read, write)]
                    #[garde(length(min = 1))]
                    pub name: String,
                }
            },
        )
        .expect("expand");
        let _file: syn::File = syn::parse2(out.clone()).expect("valid rust");
        let s = out.to_string();
        assert!(s.contains("Debug"));
        assert!(s.contains("Clone"));
        assert!(s.contains("Default"));
        assert!(s.contains("Validate"));
        assert!(s.contains("allow_unvalidated"));
        assert!(s.contains("OrmProvider < Category >"));
        assert!(s.contains("OrmProcessor < Category >"));
        assert!(s.contains("identifier"));
        assert!(s.contains("CategoryCode"));
    }

    #[test]
    fn expands_enum_with_inferred_path_and_derives() {
        let out = expand_api_resource_attr(
            quote!(
                tag = "Reference",
                types = ["https://schema.org/OrderStatus"]
            ),
            quote! {
                pub enum OrderStatus {
                    Pending,
                    Shipped,
                }
            },
        )
        .expect("expand");
        let _file: syn::File = syn::parse2(out.clone()).expect("valid rust");
        let s = out.to_string();
        assert!(s.contains("Copy"));
        assert!(s.contains("PartialEq"));
        assert!(s.contains("Eq"));
        assert!(s.contains("/order-statuses"));
    }

    #[test]
    fn avoids_duplicate_derives_and_skips_garde_when_unused() {
        let out = expand_api_resource_attr(
            quote!(orm = "read", operations(get)),
            quote! {
                #[derive(Debug, PartialEq)]
                pub struct Book {
                    #[api(read, identifier)]
                    pub id: i32,
                    #[api(read)]
                    pub title: String,
                }
            },
        )
        .expect("expand");
        let _file: syn::File = syn::parse2(out.clone()).expect("valid rust");
        let s = out.to_string();
        assert!(s.contains("OrmProvider < Book >"));
        assert!(!s.contains("OrmProcessor"));
        assert!(!s.contains("allow_unvalidated"));
        assert!(!s.contains("Validate"));
    }
}

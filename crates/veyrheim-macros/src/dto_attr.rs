//! Implementation of the `#[veyrheim::api_dto]` / `#[veyrheim::api_dto(...)]` attribute macro.
//!
//! Eliminates repetitive `#[derive(Debug, Clone, Serialize, Deserialize, garde::Validate, ApiDto)]`
//! and `#[garde(allow_unvalidated)]` boilerplate on custom operation input and output DTOs.

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{ItemStruct, Meta, Path, Token, parse_quote};

use crate::attr_helpers::{
    existing_derive_names, has_any_garde_attr, has_garde_allow_unvalidated, has_serde_crate_attr,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DtoDirection {
    Auto,
    Input,
    Output,
    Io,
}

struct DtoAttrArgs {
    items: Vec<Meta>,
    direction: DtoDirection,
    explicit_validate: bool,
    crate_path: Option<Path>,
}

impl Parse for DtoAttrArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let raw = Punctuated::<Meta, Token![,]>::parse_terminated(input)?;
        let mut items = Vec::with_capacity(raw.len());
        let mut direction = DtoDirection::Auto;
        let mut explicit_validate = false;
        let mut crate_path = None;

        for meta in raw {
            if let Some(ident) = meta.path().get_ident() {
                match ident.to_string().as_str() {
                    "input" if matches!(meta, Meta::Path(_)) => {
                        direction = DtoDirection::Input;
                        continue;
                    }
                    "output" if matches!(meta, Meta::Path(_)) => {
                        direction = DtoDirection::Output;
                        continue;
                    }
                    "io" if matches!(meta, Meta::Path(_)) => {
                        direction = DtoDirection::Io;
                        continue;
                    }
                    "validate" => {
                        explicit_validate = true;
                        items.push(meta);
                        continue;
                    }
                    "crate" => {
                        if let Meta::NameValue(nv) = &meta {
                            crate_path = parse_crate_expr(&nv.value)?;
                        }
                        items.push(meta);
                        continue;
                    }
                    _ => {}
                }
            }
            items.push(meta);
        }

        Ok(Self {
            items,
            direction,
            explicit_validate,
            crate_path,
        })
    }
}

fn parse_crate_expr(expr: &syn::Expr) -> syn::Result<Option<Path>> {
    match expr {
        syn::Expr::Path(ep) => Ok(Some(ep.path.clone())),
        syn::Expr::Lit(el) => {
            if let syn::Lit::Str(s) = &el.lit {
                Ok(Some(s.parse::<Path>()?))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

pub fn expand_api_dto_attr(
    args_tokens: TokenStream,
    item_tokens: TokenStream,
) -> syn::Result<TokenStream> {
    let args: DtoAttrArgs = syn::parse2(args_tokens)?;
    let mut item_struct: ItemStruct = syn::parse2(item_tokens)?;

    let core_path: Path = args
        .crate_path
        .clone()
        .unwrap_or_else(|| parse_quote!(::veyrheim::core));
    let serde_path_str = format!("{}::__private::serde", path_to_string(&core_path));

    let existing = existing_derive_names(&item_struct.attrs);
    let mut derives: Vec<Path> = Vec::new();
    let mut added_serde = false;

    if !existing.contains("Debug") {
        derives.push(parse_quote!(::core::fmt::Debug));
    }
    if !existing.contains("Clone") {
        derives.push(parse_quote!(::core::clone::Clone));
    }

    let has_ser = existing.contains("Serialize");
    let has_de = existing.contains("Deserialize");
    match args.direction {
        DtoDirection::Input => {
            if !has_de {
                derives.push(parse_quote!(#core_path::__private::serde::Deserialize));
                added_serde = true;
            }
        }
        DtoDirection::Output => {
            if !has_ser {
                derives.push(parse_quote!(#core_path::__private::serde::Serialize));
                added_serde = true;
            }
        }
        DtoDirection::Io => {
            if !has_ser {
                derives.push(parse_quote!(#core_path::__private::serde::Serialize));
                added_serde = true;
            }
            if !has_de {
                derives.push(parse_quote!(#core_path::__private::serde::Deserialize));
                added_serde = true;
            }
        }
        DtoDirection::Auto => {
            if !has_ser && !has_de {
                derives.push(parse_quote!(#core_path::__private::serde::Serialize));
                derives.push(parse_quote!(#core_path::__private::serde::Deserialize));
                added_serde = true;
            }
        }
    }

    let needs_garde =
        args.explicit_validate || has_any_garde_attr(&item_struct.attrs, &item_struct.fields);
    if needs_garde && !existing.contains("Validate") {
        derives.push(parse_quote!(::veyrheim::garde::Validate));
    }
    if !existing.contains("ApiDto") {
        if args.crate_path.is_some() {
            derives.push(parse_quote!(ApiDto));
        } else {
            derives.push(parse_quote!(::veyrheim::ApiDto));
        }
    }

    if !derives.is_empty() {
        item_struct
            .attrs
            .push(parse_quote!(#[derive(#(#derives),*)]));
    }
    if added_serde && !has_serde_crate_attr(&item_struct.attrs) {
        item_struct
            .attrs
            .push(parse_quote!(#[serde(crate = #serde_path_str)]));
    }
    if needs_garde && !has_garde_allow_unvalidated(&item_struct.attrs) {
        item_struct
            .attrs
            .push(parse_quote!(#[garde(allow_unvalidated)]));
    }
    if !args.items.is_empty() {
        let forwarded = &args.items;
        item_struct
            .attrs
            .push(parse_quote!(#[api(#(#forwarded),*)]));
    }

    Ok(quote!(#item_struct))
}

fn path_to_string(path: &Path) -> String {
    let mut out = String::new();
    if path.leading_colon.is_some() {
        out.push_str("::");
    }
    for (idx, seg) in path.segments.iter().enumerate() {
        if idx > 0 {
            out.push_str("::");
        }
        out.push_str(&seg.ident.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_input_dto_with_garde_and_serde() {
        let out = expand_api_dto_attr(
            quote!(input),
            quote! {
                pub struct LoginInput {
                    #[garde(email)]
                    pub email: String,
                    pub password: String,
                }
            },
        )
        .expect("expand");
        let s = out.to_string();
        assert!(s.contains("Deserialize"));
        assert!(!s.contains("Serialize"));
        assert!(s.contains("Validate"));
        assert!(s.contains("allow_unvalidated"));
        assert!(s.contains("ApiDto"));
    }

    #[test]
    fn expands_output_dto_without_garde() {
        let out = expand_api_dto_attr(
            quote!(output),
            quote! {
                pub struct AuthSession {
                    pub access_token: String,
                }
            },
        )
        .expect("expand");
        let s = out.to_string();
        assert!(s.contains("Serialize"));
        assert!(!s.contains("Deserialize"));
        assert!(!s.contains("Validate"));
        assert!(s.contains("ApiDto"));
    }

    #[test]
    fn expands_bare_dto_with_both_serialize_and_deserialize() {
        let out = expand_api_dto_attr(
            quote!(),
            quote! {
                pub struct Payload {
                    pub name: String,
                }
            },
        )
        .expect("expand");
        let s = out.to_string();
        assert!(s.contains("Serialize"));
        assert!(s.contains("Deserialize"));
        assert!(s.contains("serde (crate ="));
    }
}

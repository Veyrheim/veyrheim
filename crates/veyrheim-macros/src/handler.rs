//! Implementation of the `#[provider(...)]` and `#[processor(...)]` attribute macros.
//!
//! Eliminates repetitive struct + `new(...)` + `App::provider(...)` boilerplate by generating the
//! concrete struct, `const fn new(...)`, and startup `from_registry(...)` dependency injection
//! directly from a trait `impl` block.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Ident, ImplItem, ItemImpl, Path, Token, Type, Visibility, parse_quote};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HandlerKind {
    Provider,
    Processor,
}

impl HandlerKind {
    const fn attr_name(self) -> &'static str {
        match self {
            Self::Provider => "#[provider]",
            Self::Processor => "#[processor]",
        }
    }

    const fn role_label(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Processor => "processor",
        }
    }
}

struct FieldSpec {
    name: Ident,
    ty: Type,
}

struct HandlerArgs {
    vis: Visibility,
    core_crate: Path,
    fields: Vec<FieldSpec>,
}

impl Parse for HandlerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut vis: Option<Visibility> = None;
        let mut core_crate: Option<Path> = None;
        let mut fields: Vec<FieldSpec> = Vec::new();
        let mut seen_names: HashSet<String> = HashSet::new();

        while !input.is_empty() {
            if input.peek(Token![pub]) {
                let parsed_vis: Visibility = input.parse()?;
                if vis.is_some() {
                    return Err(syn::Error::new(
                        parsed_vis.span(),
                        "duplicate visibility specifier",
                    ));
                }
                vis = Some(parsed_vis);
            } else if input.peek(Token![crate]) {
                let kw: Token![crate] = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                let path: Path = input.parse()?;
                if core_crate.is_some() {
                    return Err(syn::Error::new(kw.span(), "duplicate `crate = ...` option"));
                }
                core_crate = Some(path);
            } else {
                let name: Ident = input.parse()?;
                let _colon: Token![:] = input.parse()?;
                let ty: Type = input.parse()?;
                let key = name.to_string();
                if !seen_names.insert(key) {
                    return Err(syn::Error::new(
                        name.span(),
                        format!("duplicate injected field `{name}`"),
                    ));
                }
                fields.push(FieldSpec { name, ty });
            }

            if !input.is_empty() {
                let _comma: Token![,] = input.parse()?;
            }
        }

        let vis = vis.unwrap_or_else(|| parse_quote!(pub));
        let core_crate = core_crate.unwrap_or_else(|| parse_quote!(::veyrheim::core));
        Ok(Self {
            vis,
            core_crate,
            fields,
        })
    }
}

pub fn expand_handler(
    kind: HandlerKind,
    args_tokens: TokenStream,
    item_tokens: TokenStream,
) -> syn::Result<TokenStream> {
    let args: HandlerArgs = syn::parse2(args_tokens)?;
    let mut item_impl: ItemImpl = syn::parse2(item_tokens).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "{} must be applied to a trait `impl` block (e.g. `impl ItemProvider<Book> for BookItemProvider`)",
                kind.attr_name()
            ),
        )
    })?;

    validate_trait_impl(kind, &item_impl)?;
    let struct_ident = extract_struct_ident(&item_impl.self_ty)?;

    // Move doc comments from the `impl` block onto the generated struct so `missing_docs` is
    // satisfied cleanly without duplicating documentation on the trait impl.
    let (doc_attrs, remaining_attrs): (Vec<Attribute>, Vec<Attribute>) = item_impl
        .attrs
        .into_iter()
        .partition(|attr| attr.path().is_ident("doc"));
    item_impl.attrs = remaining_attrs;

    let struct_docs: Vec<Attribute> = if doc_attrs.is_empty() {
        let fallback = format!(
            "Auto-generated Veyrheim {} `{struct_ident}`.",
            kind.role_label()
        );
        vec![parse_quote!(#[doc = #fallback])]
    } else {
        doc_attrs
    };

    let has_manual_from_registry = item_impl
        .items
        .iter()
        .any(|item| matches!(item, ImplItem::Fn(func) if func.sig.ident == "from_registry"));

    if !has_manual_from_registry {
        item_impl
            .items
            .push(build_from_registry_method(&args.core_crate, &args.fields));
    }

    let vis = &args.vis;
    let struct_def = build_struct_and_ctor(vis, &struct_ident, &struct_docs, &args.fields);

    Ok(quote! {
        #struct_def
        #item_impl
    })
}

fn validate_trait_impl(kind: HandlerKind, item_impl: &ItemImpl) -> syn::Result<()> {
    let Some((trait_path, _)) = &item_impl.trait_ else {
        return Err(syn::Error::new(
            item_impl.impl_token.span(),
            format!(
                "{} must be applied to a trait `impl` block (for example `impl ItemProvider<Book> for BookItemProvider`)",
                kind.attr_name()
            ),
        ));
    };

    if !item_impl.generics.params.is_empty() {
        return Err(syn::Error::new(
            item_impl.generics.span(),
            format!(
                "{} does not support generic `impl` blocks; declare the struct manually instead",
                kind.attr_name()
            ),
        ));
    }

    if let Some(last_seg) = trait_path.segments.last() {
        let trait_name = last_seg.ident.to_string();
        match (kind, trait_name.as_str()) {
            (HandlerKind::Provider, "Processor") => {
                return Err(syn::Error::new(
                    last_seg.ident.span(),
                    "`#[provider]` cannot be applied to a `Processor` impl; use `#[processor(...)]` instead",
                ));
            }
            (HandlerKind::Processor, "ItemProvider" | "CollectionProvider") => {
                return Err(syn::Error::new(
                    last_seg.ident.span(),
                    "`#[processor]` cannot be applied to a provider impl; use `#[provider(...)]` instead",
                ));
            }
            _ => {}
        }
    }

    Ok(())
}

fn extract_struct_ident(self_ty: &Type) -> syn::Result<Ident> {
    if let Type::Path(type_path) = self_ty
        && type_path.qself.is_none()
        && type_path.path.leading_colon.is_none()
        && type_path.path.segments.len() == 1
        && let Some(seg) = type_path.path.segments.first()
        && seg.arguments.is_empty()
    {
        return Ok(seg.ident.clone());
    }

    Err(syn::Error::new(
        self_ty.span(),
        "expected a simple struct name as the `impl` target type (for example `for BookItemProvider`)",
    ))
}

fn build_struct_and_ctor(
    vis: &Visibility,
    struct_ident: &Ident,
    struct_docs: &[Attribute],
    fields: &[FieldSpec],
) -> TokenStream {
    let ctor_doc = format!("Creates a new [`{struct_ident}`].");

    if fields.is_empty() {
        quote! {
            #(#struct_docs)*
            #[derive(Default, Clone, Copy, Debug)]
            #vis struct #struct_ident;

            impl #struct_ident {
                #[doc = #ctor_doc]
                #[allow(dead_code)]
                #[must_use]
                #vis const fn new() -> Self {
                    Self
                }
            }
        }
    } else {
        let names: Vec<&Ident> = fields.iter().map(|f| &f.name).collect();
        let types: Vec<&Type> = fields.iter().map(|f| &f.ty).collect();
        quote! {
            #(#struct_docs)*
            #vis struct #struct_ident {
                #(
                    #names: #types,
                )*
            }

            impl #struct_ident {
                #[doc = #ctor_doc]
                #[allow(dead_code)]
                #[must_use]
                #vis const fn new(#(#names: #types),*) -> Self {
                    Self {
                        #(#names,)*
                    }
                }
            }
        }
    }
}

fn build_from_registry_method(core_crate: &Path, fields: &[FieldSpec]) -> ImplItem {
    if fields.is_empty() {
        parse_quote! {
            fn from_registry(
                _registry: &#core_crate::StateRegistry,
            ) -> ::core::result::Result<::core::option::Option<Self>, &'static str> {
                ::core::result::Result::Ok(::core::option::Option::Some(Self))
            }
        }
    } else {
        let names: Vec<&Ident> = fields.iter().map(|f| &f.name).collect();
        let types: Vec<&Type> = fields.iter().map(|f| &f.ty).collect();
        parse_quote! {
            fn from_registry(
                registry: &#core_crate::StateRegistry,
            ) -> ::core::result::Result<::core::option::Option<Self>, &'static str> {
                ::core::result::Result::Ok(::core::option::Option::Some(Self {
                    #(
                        #names: registry.resolve_state::<#types>()?,
                    )*
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_provider_and_processor_handlers_with_and_without_fields() {
        let out_empty = expand_handler(
            HandlerKind::Provider,
            quote!(),
            quote! {
                impl ItemProvider<Book> for BookProvider {
                    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
                        Ok(None)
                    }
                }
            },
        )
        .expect("empty provider should expand");
        let parsed: syn::File = syn::parse2(out_empty.clone()).expect("valid rust");
        assert!(out_empty.to_string().contains("struct BookProvider"));
        assert!(out_empty.to_string().contains("fn from_registry"));
        assert!(parsed.items.len() >= 3);

        let out_fields = expand_handler(
            HandlerKind::Processor,
            quote!(pub(crate), crate = ::veyrheim_core, db: DbPool),
            quote! {
                impl Processor<Book> for BookProc {
                    async fn process(&self, data: Book, ctx: &ProcessContext<Book>) -> Result<Option<Book>, ApiError> {
                        Ok(Some(data))
                    }
                }
            },
        )
        .expect("processor with field should expand");
        let _parsed: syn::File = syn::parse2(out_fields.clone()).expect("valid rust");
        assert!(out_fields.to_string().contains("resolve_state"));
    }

    #[test]
    fn rejects_invalid_handler_args_and_mismatched_traits() {
        assert!(
            expand_handler(
                HandlerKind::Provider,
                quote!(db: Pool, db: Pool),
                quote!(impl ItemProvider<Book> for P {})
            )
            .is_err()
        );
        assert!(
            expand_handler(
                HandlerKind::Provider,
                quote!(),
                quote!(impl Processor<Book> for P {})
            )
            .is_err()
        );
        assert!(
            expand_handler(
                HandlerKind::Processor,
                quote!(),
                quote!(
                    struct NotAnImpl;
                )
            )
            .is_err()
        );
    }
}

//! Implementation of the `#[provider(...)]`, `#[processor(...)]`, `#[authenticator(...)]`,
//! `#[voter(...)]`, and `#[hook(...)]` attribute macros.
//!
//! Eliminates repetitive struct + `new(...)` + `App::*` registration boilerplate by generating the
//! concrete struct, `const fn new(...)`, startup `from_registry(...)` dependency injection, and
//! (for authenticators, voters, and hooks) `inventory`-based interface-tagged auto-discovery
//! directly from a trait `impl` block.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{
    Attribute, Ident, ImplItem, ItemImpl, LitInt, Path, Token, Type, Visibility, parse_quote,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HandlerKind {
    Provider,
    Processor,
    Authenticator,
    Voter,
    Hook,
}

impl HandlerKind {
    const fn attr_name(self) -> &'static str {
        match self {
            Self::Provider => "#[provider]",
            Self::Processor => "#[processor]",
            Self::Authenticator => "#[authenticator]",
            Self::Voter => "#[voter]",
            Self::Hook => "#[hook]",
        }
    }

    const fn role_label(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Processor => "processor",
            Self::Authenticator => "authenticator",
            Self::Voter => "security voter",
            Self::Hook => "lifecycle hook",
        }
    }

    const fn is_service(self) -> bool {
        matches!(self, Self::Authenticator | Self::Voter | Self::Hook)
    }
}

struct FieldSpec {
    name: Ident,
    ty: Type,
}

struct HandlerArgs {
    vis: Visibility,
    core_crate: Path,
    uses_default_facade: bool,
    priority: i32,
    fields: Vec<FieldSpec>,
}

impl Parse for HandlerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut vis: Option<Visibility> = None;
        let mut core_crate: Option<Path> = None;
        let mut priority: Option<i32> = None;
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
            } else if input.peek(Ident) && input.peek2(Token![=]) {
                let key: Ident = input.parse()?;
                let _eq: Token![=] = input.parse()?;
                if key == "priority" {
                    let neg = input.peek(Token![-]);
                    if neg {
                        let _minus: Token![-] = input.parse()?;
                    }
                    let lit: LitInt = input.parse()?;
                    let value = lit.base10_parse::<i32>()?;
                    if priority.is_some() {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `priority = ...` option",
                        ));
                    }
                    priority = Some(if neg { -value } else { value });
                } else {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown option `{key} = ...`; expected `priority = <i32>` or `field: Type`"
                        ),
                    ));
                }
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
        let uses_default_facade = core_crate.is_none();
        let core_crate = core_crate.unwrap_or_else(|| parse_quote!(::veyrheim::core));
        Ok(Self {
            vis,
            core_crate,
            uses_default_facade,
            priority: priority.unwrap_or(0),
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
    if args.priority != 0 && kind != HandlerKind::Hook {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!(
                "`priority = ...` is only supported on `#[hook(...)]`, not {}",
                kind.attr_name()
            ),
        ));
    }

    let mut item_impl: ItemImpl = syn::parse2(item_tokens).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "{} must be applied to a trait `impl` block",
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

    if !kind.is_service() {
        let has_manual_from_registry = item_impl
            .items
            .iter()
            .any(|item| matches!(item, ImplItem::Fn(func) if func.sig.ident == "from_registry"));

        if !has_manual_from_registry {
            item_impl.items.push(build_handler_from_registry_method(
                &args.core_crate,
                &args.fields,
            ));
        }
    }

    let vis = &args.vis;
    let struct_def = build_struct_and_ctor(vis, &struct_ident, &struct_docs, &args.fields);
    let service_wiring = if kind.is_service() {
        build_service_wiring(kind, &struct_ident, &args)
    } else {
        quote!()
    };

    Ok(quote! {
        #struct_def
        #item_impl
        #service_wiring
    })
}

fn build_service_wiring(
    kind: HandlerKind,
    struct_ident: &Ident,
    args: &HandlerArgs,
) -> TokenStream {
    let core = &args.core_crate;
    let from_registry_body = if args.fields.is_empty() {
        quote!(::core::result::Result::Ok(Self))
    } else {
        let names: Vec<&Ident> = args.fields.iter().map(|f| &f.name).collect();
        let types: Vec<&Type> = args.fields.iter().map(|f| &f.ty).collect();
        quote! {
            ::core::result::Result::Ok(Self {
                #(
                    #names: registry.resolve_state::<#types>()?,
                )*
            })
        }
    };

    let auto_register = if args.uses_default_facade {
        match kind {
            HandlerKind::Authenticator => {
                quote!(::veyrheim::__register_discovered_authenticator!(#struct_ident);)
            }
            HandlerKind::Voter => {
                quote!(::veyrheim::__register_discovered_voter!(#struct_ident);)
            }
            HandlerKind::Hook => {
                let priority = args.priority;
                quote!(::veyrheim::__register_discovered_hook!(#struct_ident, #priority);)
            }
            HandlerKind::Provider | HandlerKind::Processor => quote!(),
        }
    } else {
        quote!()
    };

    quote! {
        impl #struct_ident {
            /// Constructs this service from shared dependencies registered on [`StateRegistry`].
            #[allow(dead_code)]
            pub fn from_registry(
                registry: &#core::StateRegistry,
            ) -> ::core::result::Result<Self, &'static str> {
                let _ = registry;
                #from_registry_body
            }
        }

        #auto_register
    }
}

fn validate_trait_impl(kind: HandlerKind, item_impl: &ItemImpl) -> syn::Result<()> {
    let Some((trait_path, _)) = &item_impl.trait_ else {
        return Err(syn::Error::new(
            item_impl.impl_token.span(),
            format!(
                "{} must be applied to a trait `impl` block",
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
            (HandlerKind::Authenticator, other) if other != "Authenticator" => {
                return Err(syn::Error::new(
                    last_seg.ident.span(),
                    format!(
                        "`#[authenticator]` must be applied to an `impl Authenticator` block, found `{other}`"
                    ),
                ));
            }
            (HandlerKind::Voter, other) if other != "SecurityVoter" => {
                return Err(syn::Error::new(
                    last_seg.ident.span(),
                    format!(
                        "`#[voter]` must be applied to an `impl SecurityVoter` block, found `{other}`"
                    ),
                ));
            }
            (HandlerKind::Hook, other) if other != "LifecycleHook" => {
                return Err(syn::Error::new(
                    last_seg.ident.span(),
                    format!(
                        "`#[hook]` must be applied to an `impl LifecycleHook` block, found `{other}`"
                    ),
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

fn build_handler_from_registry_method(core_crate: &Path, fields: &[FieldSpec]) -> ImplItem {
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
    fn expands_authenticator_voter_and_hook_with_auto_discovery() {
        let auth = expand_handler(
            HandlerKind::Authenticator,
            quote!(jwt: JwtConfig),
            quote! {
                impl Authenticator for JwtAuth {
                    async fn authenticate(&self, req: &AuthRequest) -> Result<Option<Principal>, ApiError> {
                        Ok(None)
                    }
                }
            },
        )
        .expect("authenticator");
        let auth_s = auth.to_string();
        assert!(auth_s.contains("__register_discovered_authenticator"));
        assert!(auth_s.contains("resolve_state :: < JwtConfig >"));

        let voter = expand_handler(
            HandlerKind::Voter,
            quote!(),
            quote! {
                impl SecurityVoter for OwnerVoter {
                    fn supports(&self, _a: &str, _r: &'static str) -> bool { false }
                    async fn vote(&self, _a: &str, _s: Option<&(dyn Any + Send + Sync)>, _p: Option<&(dyn Any + Send + Sync)>, _u: Option<&Principal>) -> Vote {
                        Vote::Abstain
                    }
                }
            },
        )
        .expect("voter");
        assert!(voter.to_string().contains("__register_discovered_voter"));

        let hook = expand_handler(
            HandlerKind::Hook,
            quote!(priority = -5),
            quote! {
                impl LifecycleHook for AuditHook {
                    async fn on_event(&self, _e: &HookEvent<'_>) -> Result<(), ApiError> {
                        Ok(())
                    }
                }
            },
        )
        .expect("hook");
        let hook_s = hook.to_string();
        assert!(hook_s.contains("__register_discovered_hook"));
        assert!(hook_s.contains("- 5i32"));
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
                HandlerKind::Authenticator,
                quote!(),
                quote!(impl LifecycleHook for A {})
            )
            .is_err()
        );
        assert!(
            expand_handler(
                HandlerKind::Voter,
                quote!(priority = 1),
                quote!(impl SecurityVoter for V {})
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

//! Code generation for read-only Rust `enum` API resources (`#[derive(ApiResource)]` on a
//! unit-variant enum).

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{DataEnum, DeriveInput, Fields, Ident, LitStr, Path};

use crate::security_expr::{ParsedSecurityExpr, parse_security_expr};

#[derive(Default)]
struct EnumAttrState {
    short_name: Option<String>,
    base_path: Option<(String, Span)>,
    jsonld_types: Vec<String>,
    description: Option<String>,
    tag: Option<String>,
    security: Option<ParsedSecurityExpr>,
    security_message: Option<String>,
    cache_headers: Option<crate::parse::ParsedCacheHeaders>,
    core_crate: Option<Path>,
}

struct ParsedEnum<'a> {
    ident: &'a Ident,
    vis: &'a syn::Visibility,
    variants: Vec<&'a Ident>,
    uses_default_facade: bool,
    core: Path,
    short_name: String,
    base_path: String,
    jsonld_types: Vec<String>,
    description: Option<String>,
    tag: Option<String>,
    security: Option<ParsedSecurityExpr>,
    security_message: Option<String>,
    cache_headers: Option<crate::parse::ParsedCacheHeaders>,
}

pub fn expand_enum_resource(input: &DeriveInput, data_enum: &DataEnum) -> syn::Result<TokenStream> {
    let parsed = parse_enum(input, data_enum)?;
    let enum_ident = parsed.ident;
    let core = &parsed.core;
    let dtos_and_trait = generate_enum_dtos_and_variant_impl(&parsed);
    let read_dto_ident = format_ident!("{enum_ident}Read");
    let write_dto_ident = format_ident!("{enum_ident}Write");
    let metadata_tok = generate_enum_metadata(&parsed);
    let resolve_tok = generate_enum_resolve(&parsed);
    let auto_discover_tok = if parsed.uses_default_facade {
        quote!(::veyrheim::__register_discovered_resource!(#enum_ident);)
    } else {
        quote!()
    };

    Ok(quote! {
        #dtos_and_trait

        impl #core::ValidateResource for #enum_ident {}

        impl #core::ApiResource for #enum_ident {
            type Id = ::std::string::String;
            type UriVariables = #core::SingleId<::std::string::String>;
            type Filterable = #core::NoFilterable;
            type Filters = #core::NoFilters;
            type ReadDto = #read_dto_ident;
            type WriteDto = #write_dto_ident;
            type PatchDto = #write_dto_ident;

            const METADATA: &'static #core::ResourceMetadata = &#metadata_tok;

            fn id(&self) -> &Self::Id {
                static SLUGS: ::std::sync::OnceLock<::std::vec::Vec<::std::string::String>> =
                    ::std::sync::OnceLock::new();
                let all = SLUGS.get_or_init(|| {
                    <Self as #core::EnumVariantResource>::all_variants()
                        .iter()
                        .map(|v| <Self as #core::EnumVariantResource>::slug(*v).to_owned())
                        .collect()
                });
                let idx = <Self as #core::EnumVariantResource>::all_variants()
                    .iter()
                    .position(|v| v == self)
                    .unwrap_or(0);
                &all[idx]
            }

            fn iri(&self) -> ::std::string::String {
                let base = Self::METADATA.base_path.trim_end_matches('/');
                ::std::format!("{base}/{}", <Self as #core::EnumVariantResource>::slug(*self))
            }

            fn to_read_dto(&self) -> Self::ReadDto {
                let slug = <Self as #core::EnumVariantResource>::slug(*self).to_owned();
                #read_dto_ident {
                    id: slug.clone(),
                    value: slug,
                    label: <Self as #core::EnumVariantResource>::label(*self).to_owned(),
                }
            }

            fn from_write_dto(_dto: Self::WriteDto) -> ::core::result::Result<Self, #core::ApiError> {
                ::core::result::Result::Err(#core::ApiError::bad_request("Enum resources are read-only."))
            }

            fn apply_write_dto(&mut self, _dto: Self::WriteDto) -> ::core::result::Result<(), #core::ApiError> {
                ::core::result::Result::Err(#core::ApiError::bad_request("Enum resources are read-only."))
            }

            fn apply_patch_dto(&mut self, _dto: Self::PatchDto) -> ::core::result::Result<(), #core::ApiError> {
                ::core::result::Result::Err(#core::ApiError::bad_request("Enum resources are read-only."))
            }
        }

        #resolve_tok
        #auto_discover_tok
    })
}

fn generate_enum_dtos_and_variant_impl(parsed: &ParsedEnum<'_>) -> TokenStream {
    let enum_ident = parsed.ident;
    let vis = parsed.vis;
    let core = &parsed.core;
    let serde_path_str = format!("{}::__private::serde", core.to_token_stream());
    let read_dto_ident = format_ident!("{enum_ident}Read");
    let write_dto_ident = format_ident!("{enum_ident}Write");
    let slugs: Vec<String> = parsed
        .variants
        .iter()
        .map(|ident| camel_to_snake(&ident.to_string()))
        .collect();
    let labels: Vec<String> = parsed.variants.iter().map(ToString::to_string).collect();
    let variants = &parsed.variants;

    quote! {
        #[doc = "Auto-generated JSON-LD read DTO for enum resource."]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, #core::__private::serde::Serialize)]
        #[serde(crate = #serde_path_str)]
        #vis struct #read_dto_ident {
            /// Canonical variant slug identifier.
            pub id: ::std::string::String,
            /// Canonical variant value.
            pub value: ::std::string::String,
            /// Human-readable variant label.
            pub label: ::std::string::String,
        }

        #[doc = "Placeholder write DTO for read-only enum resource."]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, #core::__private::serde::Deserialize)]
        #[serde(crate = #serde_path_str)]
        #vis struct #write_dto_ident {}

        impl #core::EnumVariantResource for #enum_ident {
            fn all_variants() -> &'static [Self] {
                &[#(Self::#variants),*]
            }

            fn slug(self) -> &'static str {
                match self {
                    #(Self::#variants => #slugs,)*
                }
            }

            fn from_slug(slug: &str) -> ::core::option::Option<Self> {
                match slug {
                    #(#slugs => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }

            fn label(self) -> &'static str {
                match self {
                    #(Self::#variants => #labels,)*
                }
            }
        }
    }
}

fn parse_enum<'a>(input: &'a DeriveInput, data_enum: &'a DataEnum) -> syn::Result<ParsedEnum<'a>> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(ApiResource)]` does not support generic enums",
        ));
    }
    if data_enum.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            input,
            "enum `#[derive(ApiResource)]` requires at least one unit variant",
        ));
    }

    let mut variants = Vec::with_capacity(data_enum.variants.len());
    for variant in &data_enum.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new_spanned(
                variant,
                "enum `#[derive(ApiResource)]` only supports unit variants (no tuple or struct fields)",
            ));
        }
        variants.push(&variant.ident);
    }

    let mut state = EnumAttrState::default();
    for attr in &input.attrs {
        if attr.path().is_ident("api") {
            parse_enum_api_attr(attr, &mut state)?;
        }
    }

    let (base_path, path_span) = state.base_path.ok_or_else(|| {
        syn::Error::new(
            input.ident.span(),
            "`#[derive(ApiResource)]` on an enum requires `#[api(path = \"/...\")]`",
        )
    })?;
    if !base_path.starts_with('/') {
        return Err(syn::Error::new(
            path_span,
            "`#[api(path = \"...\")]` must start with `/`",
        ));
    }

    let uses_default_facade = state.core_crate.is_none();
    let description = state
        .description
        .or_else(|| crate::parse::extract_doc_comment(&input.attrs));
    Ok(ParsedEnum {
        ident: &input.ident,
        vis: &input.vis,
        variants,
        uses_default_facade,
        core: state
            .core_crate
            .unwrap_or_else(|| syn::parse_quote!(::veyrheim::core)),
        short_name: state.short_name.unwrap_or_else(|| input.ident.to_string()),
        base_path,
        jsonld_types: state.jsonld_types,
        description,
        tag: state.tag,
        security: state.security,
        security_message: state.security_message,
        cache_headers: state.cache_headers,
    })
}

fn generate_enum_metadata(parsed: &ParsedEnum<'_>) -> TokenStream {
    let core = &parsed.core;
    let short_name = &parsed.short_name;
    let rust_type_name = parsed.ident.to_string();
    let base_path = &parsed.base_path;
    let item_uri_template = format!("{}/{{id}}", base_path.trim_end_matches('/'));
    let lower_short = camel_to_snake(short_name);
    let get_op_name = format!("get_{lower_short}");
    let col_op_name = format!("get_{lower_short}_collection");
    let jsonld_types = &parsed.jsonld_types;
    let description_tok = parsed.description.as_deref().map_or_else(
        || quote!(::core::option::Option::None),
        |s| quote!(::core::option::Option::Some(#s)),
    );
    let tag_tok = parsed.tag.as_deref().map_or_else(
        || quote!(::core::option::Option::None),
        |s| quote!(::core::option::Option::Some(#s)),
    );
    let security_tok = parsed.security.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |expr| {
            let expr_tok = expr.to_tokens(core);
            quote!(::core::option::Option::Some(&#expr_tok))
        },
    );
    let security_msg_tok = parsed.security_message.as_deref().map_or_else(
        || quote!(::core::option::Option::None),
        |s| quote!(::core::option::Option::Some(#s)),
    );

    let cache_tok = crate::codegen::option_cache_tokens(parsed.cache_headers.as_ref(), core);
    let p_id = enum_prop_meta(core, "id", true);
    let p_value = enum_prop_meta(core, "value", false);
    let p_label = enum_prop_meta(core, "label", false);
    let op_get = enum_op_meta(
        core,
        &get_op_name,
        &quote!(#core::OperationKind::Get),
        &item_uri_template,
        "EnumItemProvider",
        &security_tok,
        &security_msg_tok,
        &cache_tok,
    );
    let op_col = enum_op_meta(
        core,
        &col_op_name,
        &quote!(#core::OperationKind::GetCollection),
        base_path,
        "EnumCollectionProvider",
        &security_tok,
        &security_msg_tok,
        &cache_tok,
    );

    quote! {
        #core::ResourceMetadata {
            short_name: #short_name,
            rust_type_name: #rust_type_name,
            base_path: #base_path,
            jsonld_types: &[#(#jsonld_types),*],
            description: #description_tok,
            tag: #tag_tok,
            properties: &[#p_id, #p_value, #p_label],
            operations: &[#op_get, #op_col],
            pagination: #core::PaginationConfig::DEFAULT,
            filters: &[],
            default_order: &[],
            property_filter_enabled: false,
            max_depth: ::core::option::Option::None,
            security: #security_tok,
            cache_headers: #cache_tok,
        }
    }
}

fn enum_prop_meta(core: &Path, name: &str, identifier: bool) -> TokenStream {
    quote! {
        #core::PropertyMetadata {
            name: #name,
            serialized_name: #name,
            rust_type: "String",
            property_type: #core::PropertyType::String,
            iri: ::core::option::Option::None,
            readable: true,
            writable: false,
            identifier: #identifier,
            required: false,
            nullable: false,
            sortable: false,
            relation: #core::RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: ::core::option::Option::None,
            description: ::core::option::Option::None,
            example: ::core::option::Option::None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn enum_op_meta(
    core: &Path,
    name: &str,
    kind: &TokenStream,
    uri_template: &str,
    provider_type: &str,
    security_tok: &TokenStream,
    security_msg_tok: &TokenStream,
    cache_tok: &TokenStream,
) -> TokenStream {
    quote! {
        #core::OperationMetadata {
            name: #name,
            kind: #kind,
            method: #core::HttpMethod::Get,
            uri_template: #uri_template,
            status_code: #core::StatusCode::OK,
            provider_type: ::core::option::Option::Some(#provider_type),
            processor_type: ::core::option::Option::None,
            summary: ::core::option::Option::None,
            description: ::core::option::Option::None,
            tag: ::core::option::Option::None,
            deprecated: false,
            deprecation_reason: ::core::option::Option::None,
            sunset: ::core::option::Option::None,
            validation_groups: &["Default"],
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: #security_tok,
            security_post_denormalize: ::core::option::Option::None,
            security_message: #security_msg_tok,
            has_security_fn: false,
            messenger: false,
            cache_headers: #cache_tok,
        }
    }
}

fn generate_enum_resolve(parsed: &ParsedEnum<'_>) -> TokenStream {
    let enum_ident = parsed.ident;
    let core = &parsed.core;
    quote! {
        impl #core::ResolveOperations for #enum_ident {
            fn resolve_operations(
                registry: &#core::StateRegistry,
            ) -> ::core::result::Result<
                #core::ResolvedResourceOperations<Self>,
                ::std::vec::Vec<#core::MissingBinding>,
            > {
                let mut ops = ::std::vec::Vec::new();
                let mut errors = ::std::vec::Vec::new();
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[0];
                    match registry.resolve_item_provider::<Self, #core::SingleId<::std::string::String>, #core::EnumItemProvider<Self>>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(provider) => ops.push(#core::ResolvedOperation::Get {
                            metadata: op_meta,
                            provider,
                            guards: #core::OperationGuards::NONE,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[1];
                    match registry.resolve_collection_provider::<Self, (), #core::EnumCollectionProvider<Self>>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(provider) => ops.push(#core::ResolvedOperation::GetCollection {
                            metadata: op_meta,
                            provider,
                            guards: #core::OperationGuards::NONE,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
                if errors.is_empty() {
                    ::core::result::Result::Ok(#core::ResolvedResourceOperations {
                        metadata: <Self as #core::ApiResource>::METADATA,
                        operations: ops,
                    })
                } else {
                    ::core::result::Result::Err(errors)
                }
            }
        }
    }
}

fn parse_enum_api_attr(attr: &syn::Attribute, state: &mut EnumAttrState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident() else {
            return Err(meta.error("expected a simple `#[api(...)]` attribute key"));
        };
        match ident.to_string().as_str() {
            "short_name" => {
                state.short_name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "path" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.base_path = Some((lit.value(), lit.span()));
                Ok(())
            }
            "description" => {
                state.description = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "tag" => {
                state.tag = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "types" => {
                let value = meta.value()?;
                let content;
                syn::bracketed!(content in value);
                let items =
                    syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated(
                        &content,
                    )?;
                state
                    .jsonld_types
                    .extend(items.into_iter().map(|s| s.value()));
                Ok(())
            }
            "security" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.security = Some(parse_security_expr(&lit.value(), lit.span())?);
                Ok(())
            }
            "security_message" => {
                state.security_message = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "cache" => {
                state.cache_headers = crate::parse::parse_cache_attr(&meta)?;
                Ok(())
            }
            "crate" => {
                let value = meta.value()?;
                let path = if value.peek(LitStr) {
                    value.parse::<LitStr>()?.parse::<Path>()?
                } else {
                    value.parse::<Path>()?
                };
                state.core_crate = Some(path);
                Ok(())
            }
            other => Err(meta.error(format!(
                "unknown enum `#[api(...)]` attribute `{other}`; expected one of: \
                 `short_name`, `path`, `types`, `description`, `security`, `security_message`, `crate`"
            ))),
        }
    })
}

fn camel_to_snake(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for (idx, ch) in input.chars().enumerate() {
        if ch.is_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(src: &str) -> syn::Result<TokenStream> {
        let input: DeriveInput = syn::parse_str(src)?;
        let syn::Data::Enum(e) = &input.data else {
            panic!("expected enum");
        };
        expand_enum_resource(&input, e)
    }

    #[test]
    fn expands_enum_with_all_attributes_and_default_facade() {
        let full = expand(
            r#"
            #[api(
                crate = "::veyrheim_core",
                short_name = "WorkflowState",
                path = "/workflow-states",
                description = "Allowed workflow states",
                tag = "Workflow",
                types = ["https://schema.org/Enumeration"],
                security = "is_authenticated()",
                security_message = "Login required",
                cache(max_age = 30, public = true)
            )]
            pub enum State {
                InProgress,
                Done,
            }
            "#,
        )
        .expect("full enum should expand");
        let _file: syn::File = syn::parse2(full.clone()).expect("valid rust");
        let s = full.to_string();
        assert!(s.contains("WorkflowState"));
        assert!(s.contains("in_progress"));
        assert!(s.contains("Login required"));
        assert!(s.contains("Workflow"));

        let default_facade = expand(
            r#"
            /// Doc description.
            #[api(path = "/priorities")]
            pub enum Priority {
                Low,
                High,
            }
            "#,
        )
        .expect("default facade enum should expand");
        let _file: syn::File = syn::parse2(default_facade.clone()).expect("valid rust");
        assert!(
            default_facade
                .to_string()
                .contains("__register_discovered_resource")
        );
    }

    #[test]
    fn rejects_invalid_enum_resources() {
        let cases = [
            r#"#[api(path = "/a")] pub enum Generic<T> { A }"#,
            r#"#[api(path = "/a")] pub enum Empty {}"#,
            r#"#[api(path = "/a")] pub enum WithData { A(i32) }"#,
            "pub enum MissingPath { A }",
            r#"#[api(path = "no-slash")] pub enum BadPath { A }"#,
            r#"#[api(path = "/a", unknown = "x")] pub enum BadAttr { A }"#,
            r#"#[api(path = "/a", a::b = "x")] pub enum BadPathAttr { A }"#,
        ];

        for (idx, src) in cases.iter().enumerate() {
            assert!(
                expand(src).is_err(),
                "case {idx} should fail enum expansion"
            );
        }
    }
}

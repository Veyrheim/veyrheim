//! Code generator for `#[derive(ApiResource)]`.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Path, Type};

use crate::parse::{OpKind, ParsedField, ParsedOperation};
use crate::validate::ValidatedResource;

pub fn generate_resource(validated: &ValidatedResource<'_>) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let vis = &parsed.vis;
    let struct_ident = &parsed.struct_ident;
    let base_path = validated.base_path;
    let item_uri_template = format!("{}/{{id}}", base_path.trim_end_matches('/'));

    let serde_path_str = format!("{}::__private::serde", path_to_string(core));
    let serde_mod = quote!(#core::__private::serde);

    let read_dto_ident = format_ident!("{struct_ident}Read");
    let write_dto_ident = format_ident!("{struct_ident}Write");
    let patch_dto_ident = format_ident!("{struct_ident}Patch");

    let read_dto = generate_read_dto(
        vis,
        struct_ident,
        &read_dto_ident,
        &parsed.fields,
        &serde_mod,
        &serde_path_str,
    );
    let write_dto = generate_write_dto(
        vis,
        struct_ident,
        &write_dto_ident,
        &parsed.fields,
        &serde_mod,
        &serde_path_str,
    );
    let patch_dto = generate_patch_dto(
        vis,
        struct_ident,
        &patch_dto_ident,
        &parsed.fields,
        core,
        &serde_mod,
        &serde_path_str,
    );

    let resource_impl = generate_resource_impl(
        validated,
        &read_dto_ident,
        &write_dto_ident,
        &patch_dto_ident,
        &item_uri_template,
    );
    let resolve_ops_impl = generate_resolve_operations(struct_ident, core, &parsed.operations);

    quote! {
        #read_dto
        #write_dto
        #patch_dto
        #resource_impl
        #resolve_ops_impl
    }
}

fn generate_resource_impl(
    validated: &ValidatedResource<'_>,
    read_dto_ident: &syn::Ident,
    write_dto_ident: &syn::Ident,
    patch_dto_ident: &syn::Ident,
    item_uri_template: &str,
) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let struct_ident = &parsed.struct_ident;
    let id_field = &parsed.fields[validated.identifier_index];
    let id_ident = &id_field.ident;
    let id_ty = &id_field.ty;

    let metadata_const = generate_metadata_const(validated, item_uri_template);
    let to_read_dto_fields: Vec<TokenStream> = parsed
        .fields
        .iter()
        .filter(|f| f.readable)
        .map(|f| {
            let ident = &f.ident;
            quote!(#ident: self.#ident.clone())
        })
        .collect();

    let writable_fields: Vec<&ParsedField> = parsed.fields.iter().filter(|f| f.writable).collect();
    let has_non_writable = parsed.fields.iter().any(|f| !f.writable);
    let write_assignments: Vec<TokenStream> = writable_fields
        .iter()
        .map(|f| {
            let ident = &f.ident;
            quote!(#ident: dto.#ident)
        })
        .collect();
    let from_write_dto_body = if has_non_writable {
        quote! {
            ::core::result::Result::Ok(Self {
                #(#write_assignments,)*
                ..::core::default::Default::default()
            })
        }
    } else {
        quote! {
            ::core::result::Result::Ok(Self {
                #(#write_assignments,)*
            })
        }
    };

    let apply_patch_stmts: Vec<TokenStream> = writable_fields
        .iter()
        .map(|f| {
            let ident = &f.ident;
            let field_name = ident.to_string();
            if f.option_inner.is_some() {
                quote!(dto.#ident.apply_to_option(&mut self.#ident);)
            } else {
                quote!(dto.#ident.apply_to(&mut self.#ident, #field_name)?;)
            }
        })
        .collect();

    quote! {
        impl #core::ApiResource for #struct_ident {
            type Id = #id_ty;
            type UriVariables = #core::SingleId<#id_ty>;
            type ReadDto = #read_dto_ident;
            type WriteDto = #write_dto_ident;
            type PatchDto = #patch_dto_ident;

            const METADATA: &'static #core::ResourceMetadata = &#metadata_const;

            fn id(&self) -> &Self::Id {
                &self.#id_ident
            }

            fn to_read_dto(&self) -> Self::ReadDto {
                #read_dto_ident {
                    #(#to_read_dto_fields,)*
                }
            }

            fn from_write_dto(dto: Self::WriteDto) -> ::core::result::Result<Self, #core::ApiError> {
                let _ = &dto;
                #from_write_dto_body
            }

            fn apply_patch_dto(
                &mut self,
                dto: Self::PatchDto,
            ) -> ::core::result::Result<(), #core::ApiError> {
                let _ = &dto;
                #(#apply_patch_stmts)*
                ::core::result::Result::Ok(())
            }
        }
    }
}

fn generate_read_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated JSON-LD read DTO for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.readable)
        .map(|f| {
            let ident = &f.ident;
            let ty = &f.ty;
            let field_doc = format!("Serialized `{ident}` property.");
            quote! {
                #[doc = #field_doc]
                pub #ident: #ty
            }
        })
        .collect();

    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, #serde_mod::Serialize)]
        #[serde(crate = #serde_path_str)]
        #vis struct #dto_ident {
            #(#dto_fields,)*
        }
    }
}

fn generate_write_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated JSON-LD write DTO (`POST` / `PUT`) for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.writable)
        .map(|f| {
            let ident = &f.ident;
            let ty = &f.ty;
            let field_doc = format!("Writable `{ident}` property.");
            let default_attr = if f.option_inner.is_some() {
                quote!(#[serde(default)])
            } else {
                quote!()
            };
            quote! {
                #[doc = #field_doc]
                #default_attr
                pub #ident: #ty
            }
        })
        .collect();

    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, #serde_mod::Deserialize)]
        #[serde(crate = #serde_path_str)]
        #vis struct #dto_ident {
            #(#dto_fields,)*
        }
    }
}

fn generate_patch_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    core: &Path,
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated RFC 7396 merge-patch DTO (`PATCH`) for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.writable)
        .map(|f| {
            let ident = &f.ident;
            let inner_ty = f.option_inner.as_ref().unwrap_or(&f.ty);
            let field_doc = format!("Merge-patch field for `{ident}`.");
            quote! {
                #[doc = #field_doc]
                #[serde(default)]
                pub #ident: #core::PatchField<#inner_ty>
            }
        })
        .collect();

    quote! {
        #[doc = #doc]
        #[derive(
            ::core::fmt::Debug,
            ::core::clone::Clone,
            ::core::default::Default,
            #serde_mod::Deserialize,
        )]
        #[serde(crate = #serde_path_str)]
        #vis struct #dto_ident {
            #(#dto_fields,)*
        }
    }
}

fn generate_metadata_const(
    validated: &ValidatedResource<'_>,
    item_uri_template: &str,
) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let short_name = &parsed.short_name;
    let rust_type_name = parsed.struct_ident.to_string();
    let base_path = validated.base_path;
    let jsonld_types = &parsed.jsonld_types;
    let description = option_str_tokens(parsed.description.as_deref());
    let items_per_page = parsed.pagination.items_per_page;
    let max_items_per_page = parsed.pagination.max_items_per_page;
    let client_items_per_page = parsed.pagination.client_items_per_page;

    let property_entries: Vec<TokenStream> = parsed
        .fields
        .iter()
        .map(|f| generate_property_metadata(f, core))
        .collect();

    let short_lower = short_name.to_lowercase();
    let operation_entries: Vec<TokenStream> = parsed
        .operations
        .iter()
        .map(|op| generate_operation_metadata(op, core, &short_lower, base_path, item_uri_template))
        .collect();

    quote! {
        #core::ResourceMetadata {
            short_name: #short_name,
            rust_type_name: #rust_type_name,
            base_path: #base_path,
            jsonld_types: &[#(#jsonld_types),*],
            description: #description,
            properties: &[#(#property_entries),*],
            operations: &[#(#operation_entries),*],
            pagination: #core::PaginationConfig {
                items_per_page: #items_per_page,
                max_items_per_page: #max_items_per_page,
                client_items_per_page: #client_items_per_page,
            },
        }
    }
}

fn generate_property_metadata(field: &ParsedField, core: &Path) -> TokenStream {
    let name = field.ident.to_string();
    let rust_type = field.ty.to_token_stream().to_string();
    let prop_ty = infer_property_type(field.option_inner.as_ref().unwrap_or(&field.ty), core);
    let iri = option_str_tokens(field.iri.as_deref());
    let readable = field.readable;
    let writable = field.writable;
    let identifier = field.identifier;
    let required = field.is_required();
    let nullable = field.is_nullable();

    quote! {
        #core::PropertyMetadata {
            name: #name,
            serialized_name: #name,
            rust_type: #rust_type,
            property_type: #prop_ty,
            iri: #iri,
            readable: #readable,
            writable: #writable,
            identifier: #identifier,
            required: #required,
            nullable: #nullable,
        }
    }
}

fn generate_operation_metadata(
    op: &ParsedOperation,
    core: &Path,
    short_lower: &str,
    base_path: &str,
    item_uri_template: &str,
) -> TokenStream {
    let (op_name, kind_tok, method_tok, uri_template, status_tok) = match op.kind {
        OpKind::Get => (
            format!("get_{short_lower}"),
            quote!(#core::OperationKind::Get),
            quote!(#core::HttpMethod::Get),
            item_uri_template,
            quote!(#core::StatusCode::OK),
        ),
        OpKind::GetCollection => (
            format!("get_{short_lower}_collection"),
            quote!(#core::OperationKind::GetCollection),
            quote!(#core::HttpMethod::Get),
            base_path,
            quote!(#core::StatusCode::OK),
        ),
        OpKind::Post => (
            format!("post_{short_lower}"),
            quote!(#core::OperationKind::Post),
            quote!(#core::HttpMethod::Post),
            base_path,
            quote!(#core::StatusCode::CREATED),
        ),
        OpKind::Patch => (
            format!("patch_{short_lower}"),
            quote!(#core::OperationKind::Patch),
            quote!(#core::HttpMethod::Patch),
            item_uri_template,
            quote!(#core::StatusCode::OK),
        ),
        OpKind::Delete => (
            format!("delete_{short_lower}"),
            quote!(#core::OperationKind::Delete),
            quote!(#core::HttpMethod::Delete),
            item_uri_template,
            quote!(#core::StatusCode::NO_CONTENT),
        ),
    };

    let provider_type = op
        .provider
        .as_ref()
        .map(|p| p.ty.to_token_stream().to_string());
    let processor_type = op
        .processor
        .as_ref()
        .map(|p| p.ty.to_token_stream().to_string());
    let provider_type_tok = option_str_tokens(provider_type.as_deref());
    let processor_type_tok = option_str_tokens(processor_type.as_deref());
    let summary_tok = option_str_tokens(op.summary.as_deref());

    quote! {
        #core::OperationMetadata {
            name: #op_name,
            kind: #kind_tok,
            method: #method_tok,
            uri_template: #uri_template,
            status_code: #status_tok,
            provider_type: #provider_type_tok,
            processor_type: #processor_type_tok,
            summary: #summary_tok,
        }
    }
}

fn generate_resolve_operations(
    struct_ident: &syn::Ident,
    core: &Path,
    operations: &[ParsedOperation],
) -> TokenStream {
    let steps: Vec<TokenStream> = operations
        .iter()
        .enumerate()
        .map(|(idx, op)| generate_resolve_step(idx, op, core))
        .collect();

    quote! {
        impl #core::ResolveOperations for #struct_ident {
            fn resolve_operations(
                registry: &#core::StateRegistry,
            ) -> ::core::result::Result<
                #core::ResolvedResourceOperations<Self>,
                ::std::vec::Vec<#core::MissingBinding>,
            > {
                let mut ops = ::std::vec::Vec::new();
                let mut errors = ::std::vec::Vec::new();
                #(#steps)*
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

fn generate_resolve_step(idx: usize, op: &ParsedOperation, core: &Path) -> TokenStream {
    match op.kind {
        OpKind::Get => {
            let p = &op.provider.as_ref().expect("validated").ty;
            quote! {
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                    match registry.resolve_item_provider::<Self, <Self as #core::ApiResource>::UriVariables, #p>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(provider) => ops.push(#core::ResolvedOperation::Get {
                            metadata: op_meta,
                            provider,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::GetCollection => {
            let p = &op.provider.as_ref().expect("validated").ty;
            quote! {
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                    match registry.resolve_collection_provider::<Self, (), #p>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(provider) => ops.push(#core::ResolvedOperation::GetCollection {
                            metadata: op_meta,
                            provider,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::Post => {
            let pr = &op.processor.as_ref().expect("validated").ty;
            quote! {
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                    match registry.resolve_processor::<Self, Self, Self, <Self as #core::ApiResource>::UriVariables, #pr>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(processor) => ops.push(#core::ResolvedOperation::Post {
                            metadata: op_meta,
                            processor,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::Patch | OpKind::Delete => {
            let p = &op.provider.as_ref().expect("validated").ty;
            let pr = &op.processor.as_ref().expect("validated").ty;
            let variant = if op.kind == OpKind::Patch {
                quote!(Patch)
            } else {
                quote!(Delete)
            };
            quote! {
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                    let provider_res = registry.resolve_item_provider::<Self, <Self as #core::ApiResource>::UriVariables, #p>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    );
                    let processor_res = registry.resolve_processor::<Self, Self, Self, <Self as #core::ApiResource>::UriVariables, #pr>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    );
                    match (provider_res, processor_res) {
                        (::core::result::Result::Ok(provider), ::core::result::Result::Ok(processor)) => {
                            ops.push(#core::ResolvedOperation::#variant {
                                metadata: op_meta,
                                provider,
                                processor,
                            });
                        }
                        (p_res, pr_res) => {
                            if let ::core::result::Result::Err(missing) = p_res {
                                errors.push(missing);
                            }
                            if let ::core::result::Result::Err(missing) = pr_res {
                                errors.push(missing);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn infer_property_type(ty: &Type, core: &Path) -> TokenStream {
    let Type::Path(type_path) = ty else {
        return quote!(#core::PropertyType::Object);
    };
    let Some(last) = type_path.path.segments.last() else {
        return quote!(#core::PropertyType::Object);
    };
    match last.ident.to_string().as_str() {
        "String" | "str" => quote!(#core::PropertyType::String),
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" => quote!(#core::PropertyType::Integer),
        "f32" | "f64" => quote!(#core::PropertyType::Number),
        "bool" => quote!(#core::PropertyType::Boolean),
        "DateTime" | "DateTimeUtc" | "NaiveDateTime" | "OffsetDateTime" => {
            quote!(#core::PropertyType::DateTime)
        }
        "Decimal" => quote!(#core::PropertyType::Decimal),
        "Uuid" => quote!(#core::PropertyType::Uuid),
        "Vec" => quote!(#core::PropertyType::Array),
        _ => quote!(#core::PropertyType::Object),
    }
}

fn option_str_tokens(value: Option<&str>) -> TokenStream {
    if let Some(text) = value {
        quote!(::core::option::Option::Some(#text))
    } else {
        quote!(::core::option::Option::None)
    }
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

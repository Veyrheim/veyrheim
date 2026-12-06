//! Top-level code generator for `#[derive(ApiResource)]`.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Path, Type};

use crate::codegen_dtos::{
    GeneratedDtos, build_apply_patch_stmts, build_apply_write_stmts, build_from_write_body,
    generate_all_dtos, operation_name, read_dto_field_inits, subresource_vars_ident,
};
use crate::codegen_filters::{GeneratedFilters, generate_filters};
use crate::parse::{
    DetectedRelation, OpKind, ParsedField, ParsedOperation, ParsedResource, ParsedSortDir,
    ValidationMode,
};
use crate::validate::ValidatedResource;

pub fn generate_resource(validated: &ValidatedResource<'_>) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let base_path = validated.base_path;
    let item_uri_template = format!("{}/{{id}}", base_path.trim_end_matches('/'));

    let serde_path_str = format!("{}::__private::serde", path_to_string(core));
    let serde_mod = quote!(#core::__private::serde);

    let dtos = generate_all_dtos(parsed, &serde_mod, &serde_path_str);
    let filters = generate_filters(parsed);

    let validate_impl = generate_validate_impl(parsed);
    let resource_impl = generate_resource_impl(validated, &dtos, &filters, &item_uri_template);
    let resolve_ops_impl = generate_resolve_operations(parsed);

    let dto_tokens = &dtos.tokens;
    let filter_tokens = &filters.tokens;
    let struct_ident = &parsed.struct_ident;
    let auto_discover_tok = if parsed.uses_default_facade {
        quote!(::veyrheim::__register_discovered_resource!(#struct_ident);)
    } else {
        quote!()
    };

    quote! {
        #dto_tokens
        #filter_tokens
        #validate_impl
        #resource_impl
        #resolve_ops_impl
        #auto_discover_tok
    }
}

fn generate_validate_impl(parsed: &ParsedResource) -> TokenStream {
    let core = &parsed.core_crate;
    let struct_ident = &parsed.struct_ident;

    match parsed.validation_mode {
        ValidationMode::None => quote! {
            impl #core::ValidateResource for #struct_ident {}
        },
        ValidationMode::GardeUnit => quote! {
            impl #core::ValidateResource for #struct_ident {
                fn validate_resource(
                    &self,
                    _ctx: &#core::ValidationContext,
                ) -> ::core::result::Result<(), ::std::vec::Vec<#core::ConstraintViolation>> {
                    #core::validate_with_garde_unit(
                        self,
                        <Self as #core::ApiResource>::METADATA,
                    )
                }
            }
        },
        ValidationMode::GardeContext => quote! {
            impl #core::ValidateResource for #struct_ident {
                fn validate_resource(
                    &self,
                    ctx: &#core::ValidationContext,
                ) -> ::core::result::Result<(), ::std::vec::Vec<#core::ConstraintViolation>> {
                    #core::validate_with_garde_context(
                        self,
                        ctx,
                        <Self as #core::ApiResource>::METADATA,
                    )
                }
            }
        },
    }
}

fn generate_resource_impl(
    validated: &ValidatedResource<'_>,
    dtos: &GeneratedDtos,
    filters: &GeneratedFilters,
    item_uri_template: &str,
) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let struct_ident = &parsed.struct_ident;
    let id_field = &parsed.fields[validated.identifier_index];
    let id_ident = &id_field.ident;
    let id_ty = &id_field.ty;

    let read_ident = &dtos.read_ident;
    let write_ident = &dtos.write_ident;
    let patch_ident = &dtos.patch_ident;
    let filterable_ty = &filters.filterable_ty;
    let filters_ty = &filters.filters_ty;

    let metadata_const = generate_metadata_const(
        validated,
        item_uri_template,
        &filters.filter_metadata_entries,
    );
    let to_read_inits = read_dto_field_inits(&parsed.fields, &[]);
    let from_write_body = build_from_write_body(&parsed.fields, &[]);
    let apply_write_stmts = build_apply_write_stmts(&parsed.fields, &[]);
    let apply_patch_stmts = build_apply_patch_stmts(&parsed.fields, &[], parsed.name_converter);

    let read_op_override = generate_read_op_method(&dtos.read_op_arms, core);
    let post_op_override = generate_post_op_method(&dtos.post_op_arms, core);
    let put_op_override = generate_put_op_method(&dtos.put_op_arms, core);
    let patch_op_override = generate_patch_op_method(&dtos.patch_op_arms, core);

    quote! {
        impl #core::ApiResource for #struct_ident {
            type Id = #id_ty;
            type UriVariables = #core::SingleId<#id_ty>;
            type Filterable = #filterable_ty;
            type Filters = #filters_ty;
            type ReadDto = #read_ident;
            type WriteDto = #write_ident;
            type PatchDto = #patch_ident;

            const METADATA: &'static #core::ResourceMetadata = &#metadata_const;

            fn id(&self) -> &Self::Id {
                &self.#id_ident
            }

            fn to_read_dto(&self) -> Self::ReadDto {
                #read_ident {
                    #(#to_read_inits,)*
                }
            }

            #read_op_override

            fn from_write_dto(dto: Self::WriteDto) -> ::core::result::Result<Self, #core::ApiError> {
                let _ = &dto;
                #from_write_body
            }

            #post_op_override

            fn apply_write_dto(
                &mut self,
                dto: Self::WriteDto,
            ) -> ::core::result::Result<(), #core::ApiError> {
                let _ = &dto;
                #(#apply_write_stmts)*
                ::core::result::Result::Ok(())
            }

            #put_op_override

            fn apply_patch_dto(
                &mut self,
                dto: Self::PatchDto,
            ) -> ::core::result::Result<(), #core::ApiError> {
                let _ = &dto;
                #(#apply_patch_stmts)*
                ::core::result::Result::Ok(())
            }

            #patch_op_override
        }
    }
}

fn generate_read_op_method(arms: &[TokenStream], core: &Path) -> TokenStream {
    if arms.is_empty() {
        return quote!();
    }
    quote! {
        fn to_read_value_for_operation(
            &self,
            operation_name: &str,
        ) -> ::core::result::Result<#core::__private::serde_json::Value, #core::ApiError> {
            match operation_name {
                #(#arms,)*
                _ => #core::__private::serde_json::to_value(self.to_read_dto()).map_err(|err| {
                    #core::ApiError::internal(::std::format!(
                        "Failed to serialize resource read DTO: {err}"
                    ))
                }),
            }
        }
    }
}

fn generate_post_op_method(arms: &[TokenStream], core: &Path) -> TokenStream {
    if arms.is_empty() {
        return quote!();
    }
    quote! {
        fn from_write_bytes_for_operation(
            operation_name: &str,
            bytes: &[u8],
        ) -> ::core::result::Result<Self, #core::ApiError> {
            match operation_name {
                #(#arms,)*
                _ => {
                    let dto: Self::WriteDto = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid JSON-LD request body: {err}")
                        ))?;
                    Self::from_write_dto(dto)
                }
            }
        }
    }
}

fn generate_put_op_method(arms: &[TokenStream], core: &Path) -> TokenStream {
    if arms.is_empty() {
        return quote!();
    }
    quote! {
        fn apply_write_bytes_for_operation(
            &mut self,
            operation_name: &str,
            bytes: &[u8],
        ) -> ::core::result::Result<(), #core::ApiError> {
            match operation_name {
                #(#arms,)*
                _ => {
                    let dto: Self::WriteDto = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid JSON-LD request body: {err}")
                        ))?;
                    self.apply_write_dto(dto)
                }
            }
        }
    }
}

fn generate_patch_op_method(arms: &[TokenStream], core: &Path) -> TokenStream {
    if arms.is_empty() {
        return quote!();
    }
    quote! {
        fn apply_patch_bytes_for_operation(
            &mut self,
            operation_name: &str,
            bytes: &[u8],
        ) -> ::core::result::Result<(), #core::ApiError> {
            match operation_name {
                #(#arms,)*
                _ => {
                    let dto: Self::PatchDto = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid merge-patch payload: {err}")
                        ))?;
                    self.apply_patch_dto(dto)
                }
            }
        }
    }
}

fn generate_metadata_const(
    validated: &ValidatedResource<'_>,
    item_uri_template: &str,
    filter_entries: &[TokenStream],
) -> TokenStream {
    let parsed = validated.parsed;
    let core = &parsed.core_crate;
    let short_name = &parsed.short_name;
    let rust_type_name = parsed.struct_ident.to_string();
    let base_path = validated.base_path;
    let jsonld_types = &parsed.jsonld_types;
    let description = option_str_tokens(parsed.description.as_deref());
    let tag = option_str_tokens(parsed.tag.as_deref());
    let items_per_page = parsed.pagination.items_per_page;
    let max_items_per_page = parsed.pagination.max_items_per_page;
    let client_items_per_page = parsed.pagination.client_items_per_page;
    let partial = parsed.pagination.partial;
    let client_partial = parsed.pagination.client_partial;
    let cursor = parsed.pagination.cursor;
    let property_filter_enabled = parsed.property_filter_enabled;
    let max_depth = option_usize_tokens(parsed.max_depth);

    let property_entries: Vec<TokenStream> = parsed
        .fields
        .iter()
        .map(|f| generate_property_metadata(f, parsed.name_converter, core))
        .collect();

    let operation_entries: Vec<TokenStream> = parsed
        .operations
        .iter()
        .enumerate()
        .map(|(idx, op)| generate_operation_metadata(parsed, op, idx, base_path, item_uri_template))
        .collect();

    let default_order_entries: Vec<TokenStream> = parsed
        .default_order
        .iter()
        .map(|(name, dir, _)| {
            let serialized = parsed.name_converter.convert(name);
            let dir_tok = match dir {
                ParsedSortDir::Asc => quote!(#core::SortDirection::Asc),
                ParsedSortDir::Desc => quote!(#core::SortDirection::Desc),
            };
            quote!((#serialized, #dir_tok))
        })
        .collect();

    let security_tok = option_security_tokens(parsed.security.as_ref(), core);
    let cache_tok = option_cache_tokens(parsed.cache_headers.as_ref(), core);

    quote! {
        #core::ResourceMetadata {
            short_name: #short_name,
            rust_type_name: #rust_type_name,
            base_path: #base_path,
            jsonld_types: &[#(#jsonld_types),*],
            description: #description,
            tag: #tag,
            properties: &[#(#property_entries),*],
            operations: &[#(#operation_entries),*],
            pagination: #core::PaginationConfig {
                items_per_page: #items_per_page,
                max_items_per_page: #max_items_per_page,
                client_items_per_page: #client_items_per_page,
                partial: #partial,
                client_partial: #client_partial,
                cursor: #cursor,
            },
            filters: &[#(#filter_entries),*],
            default_order: &[#(#default_order_entries),*],
            property_filter_enabled: #property_filter_enabled,
            max_depth: #max_depth,
            security: #security_tok,
            cache_headers: #cache_tok,
        }
    }
}

fn generate_property_metadata(
    field: &ParsedField,
    converter: crate::parse::NameConverter,
    core: &Path,
) -> TokenStream {
    let name = field.ident.to_string();
    let serialized = converter.convert(&name);
    let rust_type = field.ty.to_token_stream().to_string();
    let inner_ty = field.option_inner.as_ref().unwrap_or(&field.ty);
    let prop_ty = infer_property_type(inner_ty, &field.relation, core);
    let iri = option_str_tokens(field.iri.as_deref());
    let readable = field.is_readable();
    let writable = field.is_writable();
    let identifier = field.identifier;
    let required = field.is_required();
    let nullable = field.is_nullable();
    let sortable = field.sortable;
    let read_groups = &field.read_groups;
    let write_groups = &field.write_groups;

    let relation_tok = match &field.relation {
        DetectedRelation::None => quote!(#core::RelationKind::None),
        DetectedRelation::Iri { target_name } => {
            quote!(#core::RelationKind::Iri { target: #target_name })
        }
        DetectedRelation::Embedded { target_name } => {
            let max_depth = option_usize_tokens(field.max_depth);
            quote!(#core::RelationKind::Embedded { target: #target_name, max_depth: #max_depth })
        }
    };

    let security_tok = option_security_tokens(field.security.as_ref(), core);
    let description_tok = option_str_tokens(field.description.as_deref());
    let example_tok = option_str_tokens(field.example.as_deref());

    quote! {
        #core::PropertyMetadata {
            name: #name,
            serialized_name: #serialized,
            rust_type: #rust_type,
            property_type: #prop_ty,
            iri: #iri,
            readable: #readable,
            writable: #writable,
            identifier: #identifier,
            required: #required,
            nullable: #nullable,
            sortable: #sortable,
            relation: #relation_tok,
            read_groups: &[#(#read_groups),*],
            write_groups: &[#(#write_groups),*],
            security: #security_tok,
            description: #description_tok,
            example: #example_tok,
        }
    }
}

fn operation_defaults<'a>(
    op: &'a ParsedOperation,
    core: &Path,
    base_path: &'a str,
    item_uri_template: &'a str,
) -> (TokenStream, TokenStream, &'a str, TokenStream, bool) {
    match op.kind {
        OpKind::Get => (
            quote!(#core::OperationKind::Get),
            quote!(#core::HttpMethod::Get),
            item_uri_template,
            quote!(#core::StatusCode::OK),
            false,
        ),
        OpKind::GetCollection => (
            quote!(#core::OperationKind::GetCollection),
            quote!(#core::HttpMethod::Get),
            base_path,
            quote!(#core::StatusCode::OK),
            false,
        ),
        OpKind::Post => (
            quote!(#core::OperationKind::Post),
            quote!(#core::HttpMethod::Post),
            base_path,
            quote!(#core::StatusCode::CREATED),
            false,
        ),
        OpKind::Put => (
            quote!(#core::OperationKind::Put),
            quote!(#core::HttpMethod::Put),
            item_uri_template,
            quote!(#core::StatusCode::OK),
            false,
        ),
        OpKind::Patch => (
            quote!(#core::OperationKind::Patch),
            quote!(#core::HttpMethod::Patch),
            item_uri_template,
            quote!(#core::StatusCode::OK),
            false,
        ),
        OpKind::Delete => (
            quote!(#core::OperationKind::Delete),
            quote!(#core::HttpMethod::Delete),
            item_uri_template,
            quote!(#core::StatusCode::NO_CONTENT),
            false,
        ),
        OpKind::Subresource => (
            quote!(#core::OperationKind::GetCollection),
            quote!(#core::HttpMethod::Get),
            op.subresource_path
                .as_ref()
                .map_or(base_path, |(p, _)| p.as_str()),
            quote!(#core::StatusCode::OK),
            true,
        ),
        OpKind::Custom => {
            let method_tok = match op
                .custom_method
                .as_ref()
                .map_or("GET", |(m, _)| m.as_str())
                .to_ascii_uppercase()
                .as_str()
            {
                "POST" => quote!(#core::HttpMethod::Post),
                "PUT" => quote!(#core::HttpMethod::Put),
                "PATCH" => quote!(#core::HttpMethod::Patch),
                "DELETE" => quote!(#core::HttpMethod::Delete),
                _ => quote!(#core::HttpMethod::Get),
            };
            (
                quote!(#core::OperationKind::Custom),
                method_tok,
                op.subresource_path
                    .as_ref()
                    .map_or(base_path, |(p, _)| p.as_str()),
                quote!(#core::StatusCode::OK),
                false,
            )
        }
    }
}

fn generate_operation_metadata(
    parsed: &ParsedResource,
    op: &ParsedOperation,
    idx: usize,
    base_path: &str,
    item_uri_template: &str,
) -> TokenStream {
    let core = &parsed.core_crate;
    let op_name = operation_name(parsed, op, idx);
    let (kind_tok, method_tok, uri_template, default_status_tok, is_subresource) =
        operation_defaults(op, core, base_path, item_uri_template);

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
    let description_tok = option_str_tokens(op.description.as_deref());
    let tag_tok = option_str_tokens(op.tag.as_deref());

    let val_groups: Vec<&str> = if op.validation_groups.is_empty() {
        vec!["Default"]
    } else {
        op.validation_groups.iter().map(String::as_str).collect()
    };
    let norm_groups: Vec<&str> = op.normalization_groups.iter().map(String::as_str).collect();
    let denorm_groups: Vec<&str> = op
        .denormalization_groups
        .iter()
        .map(String::as_str)
        .collect();

    let uri_var_entries: Vec<TokenStream> = op
        .uri_variables
        .iter()
        .map(|v| {
            let vname = v.ident.to_string();
            let vty = infer_property_type(&v.ty, &DetectedRelation::None, core);
            quote! {
                #core::UriVariableMetadata {
                    name: #vname,
                    property_type: #vty,
                }
            }
        })
        .collect();

    let status_tok = if let Some((code, _)) = op.status_code {
        quote!(#core::StatusCode::from_u16(#code))
    } else if op.messenger {
        quote!(#core::StatusCode::from_u16(202))
    } else {
        default_status_tok
    };
    let deprecated = op.deprecated;
    let deprecation_reason_tok = option_str_tokens(op.deprecation_reason.as_deref());
    let sunset_tok = option_str_tokens(op.sunset.as_deref());
    let security_tok = option_security_tokens(op.security.as_ref(), core);
    let post_denorm_tok = option_security_tokens(op.security_post_denormalize.as_ref(), core);
    let security_msg_tok = option_str_tokens(op.security_message.as_deref());
    let has_security_fn = op.security_fn.is_some() || op.security_post_denormalize_fn.is_some();
    let messenger = op.messenger;
    let cache_tok = option_cache_tokens(op.cache_headers.as_ref(), core);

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
            description: #description_tok,
            tag: #tag_tok,
            deprecated: #deprecated,
            deprecation_reason: #deprecation_reason_tok,
            sunset: #sunset_tok,
            validation_groups: &[#(#val_groups),*],
            normalization_groups: &[#(#norm_groups),*],
            denormalization_groups: &[#(#denorm_groups),*],
            uri_variables: &[#(#uri_var_entries),*],
            is_subresource: #is_subresource,
            security: #security_tok,
            security_post_denormalize: #post_denorm_tok,
            security_message: #security_msg_tok,
            has_security_fn: #has_security_fn,
            messenger: #messenger,
            cache_headers: #cache_tok,
        }
    }
}

pub(crate) fn option_cache_tokens(
    cache: Option<&crate::parse::ParsedCacheHeaders>,
    core: &Path,
) -> TokenStream {
    cache.map_or_else(
        || quote!(::core::option::Option::None),
        |c| {
            let opt_u32 = |v: Option<u32>| {
                v.map_or_else(
                    || quote!(::core::option::Option::None),
                    |n| quote!(::core::option::Option::Some(#n)),
                )
            };
            let max_age = opt_u32(c.max_age);
            let shared_max_age = opt_u32(c.shared_max_age);
            let swr = opt_u32(c.stale_while_revalidate);
            let sie = opt_u32(c.stale_if_error);
            let public = c.public.map_or_else(
                || quote!(::core::option::Option::None),
                |b| quote!(::core::option::Option::Some(#b)),
            );
            let vary = &c.vary;
            let etag = c.etag;
            quote! {
                ::core::option::Option::Some(#core::CacheHeadersConfig {
                    max_age: #max_age,
                    shared_max_age: #shared_max_age,
                    stale_while_revalidate: #swr,
                    stale_if_error: #sie,
                    public: #public,
                    vary: &[#(#vary),*],
                    etag: #etag,
                })
            }
        },
    )
}

fn option_security_tokens(
    expr: Option<&crate::security_expr::ParsedSecurityExpr>,
    core: &Path,
) -> TokenStream {
    expr.map_or_else(
        || quote!(::core::option::Option::None),
        |e| {
            let tok = e.to_tokens(core);
            quote!(::core::option::Option::Some(&#tok))
        },
    )
}

fn guards_tokens(op: &ParsedOperation, core: &Path) -> TokenStream {
    let sec_fn = op.security_fn.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |path| quote!(::core::option::Option::Some(#path)),
    );
    let post_fn = op.security_post_denormalize_fn.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |path| quote!(::core::option::Option::Some(#path)),
    );
    quote! {
        #core::OperationGuards {
            security_fn: #sec_fn,
            security_post_denormalize_fn: #post_fn,
        }
    }
}

fn generate_resolve_operations(parsed: &ParsedResource) -> TokenStream {
    let struct_ident = &parsed.struct_ident;
    let core = &parsed.core_crate;
    let steps: Vec<TokenStream> = parsed
        .operations
        .iter()
        .enumerate()
        .map(|(idx, op)| generate_resolve_step(parsed, idx, op))
        .collect();

    let dto_schema_entries: Vec<TokenStream> = parsed
        .operations
        .iter()
        .enumerate()
        .filter(|(_, op)| op.input.is_some() || op.output.is_some())
        .map(|(idx, op)| {
            let op_name = operation_name(parsed, op, idx);
            let has_custom_input = op.input.is_some();
            let has_custom_output = op.output.is_some();
            let input_expr = op.input.as_ref().map_or_else(
                || quote!(::core::option::Option::None),
                |in_ty| {
                    let i = &in_ty.ty;
                    quote! {{
                        #[allow(unused_imports, clippy::needless_borrow)]
                        use #core::__private::{DtoProbe, FallbackApiDtoSchema as _, HasApiDtoSchema as _};
                        (&DtoProbe::<#i>::new()).dto_schema()
                    }}
                },
            );
            let output_expr = op.output.as_ref().map_or_else(
                || quote!(::core::option::Option::None),
                |out_ty| {
                    let o = &out_ty.ty;
                    quote! {{
                        #[allow(unused_imports, clippy::needless_borrow)]
                        use #core::__private::{DtoProbe, FallbackApiDtoSchema as _, HasApiDtoSchema as _};
                        (&DtoProbe::<#o>::new()).dto_schema()
                    }}
                },
            );
            quote! {
                #core::OperationDtoSchemas {
                    operation_name: #op_name,
                    input: #input_expr,
                    output: #output_expr,
                    has_custom_input: #has_custom_input,
                    has_custom_output: #has_custom_output,
                }
            }
        })
        .collect();

    let dto_schemas_method = if dto_schema_entries.is_empty() {
        quote!()
    } else {
        quote! {
            fn dto_schemas() -> ::std::vec::Vec<#core::OperationDtoSchemas> {
                ::std::vec![#(#dto_schema_entries),*]
            }
        }
    };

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

            #dto_schemas_method
        }
    }
}

fn generate_resolve_step(parsed: &ParsedResource, idx: usize, op: &ParsedOperation) -> TokenStream {
    let core = &parsed.core_crate;
    let guards = guards_tokens(op, core);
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
                            guards: #guards,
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
                            guards: #guards,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::Subresource => {
            let p = &op.provider.as_ref().expect("validated").ty;
            let vars_ident = subresource_vars_ident(parsed, op, idx);
            quote! {
                {
                    let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                    match registry.resolve_subresource_collection_provider::<Self, #vars_ident, #p>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    ) {
                        ::core::result::Result::Ok(provider) => ops.push(#core::ResolvedOperation::SubresourceGetCollection {
                            metadata: op_meta,
                            provider,
                            guards: #guards,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::Post | OpKind::Put | OpKind::Patch if op.input.is_some() || op.output.is_some() => {
            generate_resolve_typed_write_step(idx, op, core, &guards)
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
                            guards: #guards,
                        }),
                        ::core::result::Result::Err(missing) => errors.push(missing),
                    }
                }
            }
        }
        OpKind::Put | OpKind::Patch | OpKind::Delete => {
            generate_resolve_item_write_step(idx, op, core, &guards)
        }
        OpKind::Custom => generate_resolve_custom_step(idx, op, core, &guards),
    }
}

fn resolve_typed_processor_expr(op: &ParsedOperation, core: &Path) -> TokenStream {
    let pr = &op.processor.as_ref().expect("validated").ty;
    match (&op.input, &op.output) {
        (Some(in_ty), Some(out_ty)) => {
            let i = &in_ty.ty;
            let o = &out_ty.ty;
            quote! {{
                #[allow(unused_imports, clippy::needless_borrow)]
                use #core::__private::{DtoProbe, FallbackApiDtoValidator as _, HasApiDtoValidator as _};
                let validator = (&DtoProbe::<#i>::new()).dto_validator();
                registry.resolve_typed_io_processor_with_validator::<Self, #i, #o, #pr>(
                    <Self as #core::ApiResource>::METADATA.short_name,
                    op_meta,
                    validator,
                )
            }}
        }
        (Some(in_ty), None) => {
            let i = &in_ty.ty;
            quote! {{
                #[allow(unused_imports, clippy::needless_borrow)]
                use #core::__private::{DtoProbe, FallbackApiDtoValidator as _, HasApiDtoValidator as _};
                let validator = (&DtoProbe::<#i>::new()).dto_validator();
                registry.resolve_typed_input_processor_with_validator::<Self, #i, #pr>(
                    <Self as #core::ApiResource>::METADATA.short_name,
                    op_meta,
                    validator,
                )
            }}
        }
        (None, Some(out_ty)) => {
            let o = &out_ty.ty;
            let no_body_method = op.kind == OpKind::Custom
                && matches!(
                    op.custom_method
                        .as_ref()
                        .map_or("GET", |(m, _)| m.as_str())
                        .to_ascii_uppercase()
                        .as_str(),
                    "GET" | "DELETE"
                );
            if no_body_method {
                quote! {
                    registry.resolve_typed_io_processor::<Self, (), #o, #pr>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    )
                }
            } else {
                quote! {
                    registry.resolve_typed_output_processor::<Self, #o, #pr>(
                        <Self as #core::ApiResource>::METADATA.short_name,
                        op_meta,
                    )
                }
            }
        }
        (None, None) => {
            quote! {
                registry.resolve_typed_input_processor::<Self, Self, #pr>(
                    <Self as #core::ApiResource>::METADATA.short_name,
                    op_meta,
                )
            }
        }
    }
}

fn generate_resolve_typed_write_step(
    idx: usize,
    op: &ParsedOperation,
    core: &Path,
    guards: &TokenStream,
) -> TokenStream {
    let proc_expr = resolve_typed_processor_expr(op, core);
    if let Some(prov) = &op.provider {
        let p = &prov.ty;
        quote! {
            {
                let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                let provider_res = registry.resolve_item_provider::<Self, <Self as #core::ApiResource>::UriVariables, #p>(
                    <Self as #core::ApiResource>::METADATA.short_name,
                    op_meta,
                );
                let processor_res = #proc_expr;
                match (provider_res, processor_res) {
                    (::core::result::Result::Ok(provider), ::core::result::Result::Ok(processor)) => {
                        ops.push(#core::ResolvedOperation::TypedWrite {
                            metadata: op_meta,
                            provider: ::core::option::Option::Some(provider),
                            processor,
                            guards: #guards,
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
    } else {
        quote! {
            {
                let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
                match #proc_expr {
                    ::core::result::Result::Ok(processor) => {
                        ops.push(#core::ResolvedOperation::TypedWrite {
                            metadata: op_meta,
                            provider: ::core::option::Option::None,
                            processor,
                            guards: #guards,
                        });
                    }
                    ::core::result::Result::Err(missing) => errors.push(missing),
                }
            }
        }
    }
}

fn generate_resolve_custom_step(
    idx: usize,
    op: &ParsedOperation,
    core: &Path,
    guards: &TokenStream,
) -> TokenStream {
    let path_str = op.subresource_path.as_ref().map_or("", |(p, _)| p.as_str());
    let has_id = path_str.contains("{id}");
    let method_upper = op
        .custom_method
        .as_ref()
        .map_or("GET", |(m, _)| m.as_str())
        .to_ascii_uppercase();

    let resolve_item = if let Some(prov) = &op.provider
        && (has_id || op.processor.is_some())
    {
        let p = &prov.ty;
        quote! {
            match registry.resolve_item_provider::<Self, <Self as #core::ApiResource>::UriVariables, #p>(
                <Self as #core::ApiResource>::METADATA.short_name,
                op_meta,
            ) {
                ::core::result::Result::Ok(p) => item_provider = ::core::option::Option::Some(p),
                ::core::result::Result::Err(e) => errors.push(e),
            }
        }
    } else {
        quote!()
    };

    let resolve_col = if let Some(prov) = &op.provider
        && !has_id
        && method_upper == "GET"
        && op.processor.is_none()
    {
        let p = &prov.ty;
        quote! {
            match registry.resolve_collection_provider::<Self, (), #p>(
                <Self as #core::ApiResource>::METADATA.short_name,
                op_meta,
            ) {
                ::core::result::Result::Ok(p) => collection_provider = ::core::option::Option::Some(p),
                ::core::result::Result::Err(e) => errors.push(e),
            }
        }
    } else {
        quote!()
    };

    let resolve_proc = if let Some(proc_spec) = &op.processor {
        let proc_expr = if op.input.is_some() || op.output.is_some() {
            resolve_typed_processor_expr(op, core)
        } else {
            let pr = &proc_spec.ty;
            quote! {
                registry.resolve_typed_input_processor::<Self, (), #pr>(
                    <Self as #core::ApiResource>::METADATA.short_name,
                    op_meta,
                )
            }
        };
        quote! {
            match #proc_expr {
                ::core::result::Result::Ok(pr) => processor = ::core::option::Option::Some(pr),
                ::core::result::Result::Err(e) => errors.push(e),
            }
        }
    } else {
        quote!()
    };

    quote! {
        {
            let op_meta = &<Self as #core::ApiResource>::METADATA.operations[#idx];
            let err_before = errors.len();
            let mut item_provider = ::core::option::Option::None;
            let mut collection_provider = ::core::option::Option::None;
            let mut processor = ::core::option::Option::None;
            #resolve_item
            #resolve_col
            #resolve_proc
            if errors.len() == err_before {
                ops.push(#core::ResolvedOperation::Custom {
                    metadata: op_meta,
                    item_provider,
                    collection_provider,
                    processor,
                    guards: #guards,
                });
            }
        }
    }
}

fn generate_resolve_item_write_step(
    idx: usize,
    op: &ParsedOperation,
    core: &Path,
    guards: &TokenStream,
) -> TokenStream {
    let p = &op.provider.as_ref().expect("validated").ty;
    let pr = &op.processor.as_ref().expect("validated").ty;
    let variant = match op.kind {
        OpKind::Put => quote!(Put),
        OpKind::Patch => quote!(Patch),
        OpKind::Delete => quote!(Delete),
        _ => unreachable!(),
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
                        guards: #guards,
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

pub(crate) fn infer_property_type(
    ty: &Type,
    relation: &DetectedRelation,
    core: &Path,
) -> TokenStream {
    match relation {
        DetectedRelation::Iri { .. } => return quote!(#core::PropertyType::Iri),
        DetectedRelation::Embedded { .. } => return quote!(#core::PropertyType::Object),
        DetectedRelation::None => {}
    }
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

pub(crate) fn option_str_tokens(value: Option<&str>) -> TokenStream {
    if let Some(text) = value {
        quote!(::core::option::Option::Some(#text))
    } else {
        quote!(::core::option::Option::None)
    }
}

fn option_usize_tokens(value: Option<usize>) -> TokenStream {
    if let Some(n) = value {
        quote!(::core::option::Option::Some(#n))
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

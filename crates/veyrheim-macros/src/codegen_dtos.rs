//! DTO, serialization-group, and subresource `UriVariables` code generation.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Path;

use crate::parse::{
    NameConverter, OpKind, ParsedField, ParsedOperation, ParsedResource, to_pascal_case,
};

pub struct GeneratedDtos {
    pub read_ident: syn::Ident,
    pub write_ident: syn::Ident,
    pub patch_ident: syn::Ident,
    pub tokens: TokenStream,
    pub read_op_arms: Vec<TokenStream>,
    pub post_op_arms: Vec<TokenStream>,
    pub put_op_arms: Vec<TokenStream>,
    pub patch_op_arms: Vec<TokenStream>,
}

pub fn generate_all_dtos(
    parsed: &ParsedResource,
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> GeneratedDtos {
    let vis = &parsed.vis;
    let struct_ident = &parsed.struct_ident;
    let core = &parsed.core_crate;
    let converter = parsed.name_converter;

    let read_ident = format_ident!("{struct_ident}Read");
    let write_ident = format_ident!("{struct_ident}Write");
    let patch_ident = format_ident!("{struct_ident}Patch");

    let mut defs = Vec::new();
    defs.push(generate_read_dto(
        vis,
        struct_ident,
        &read_ident,
        &parsed.fields,
        &[],
        converter,
        serde_mod,
        serde_path_str,
    ));
    defs.push(generate_write_dto(
        vis,
        struct_ident,
        &write_ident,
        &parsed.fields,
        &[],
        converter,
        serde_mod,
        serde_path_str,
    ));
    defs.push(generate_patch_dto(
        vis,
        struct_ident,
        &patch_ident,
        &parsed.fields,
        &[],
        converter,
        core,
        serde_mod,
        serde_path_str,
    ));

    let mut read_op_arms = Vec::new();
    let mut post_op_arms = Vec::new();
    let mut put_op_arms = Vec::new();
    let mut patch_op_arms = Vec::new();

    for (idx, op) in parsed.operations.iter().enumerate() {
        generate_operation_group_dtos(
            parsed,
            op,
            idx,
            serde_mod,
            serde_path_str,
            &mut defs,
            &mut read_op_arms,
            &mut post_op_arms,
            &mut put_op_arms,
            &mut patch_op_arms,
        );
        if op.kind == OpKind::Subresource {
            defs.push(generate_subresource_uri_vars(parsed, op, idx));
        }
    }

    GeneratedDtos {
        read_ident,
        write_ident,
        patch_ident,
        tokens: quote!(#(#defs)*),
        read_op_arms,
        post_op_arms,
        put_op_arms,
        patch_op_arms,
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_operation_group_dtos(
    parsed: &ParsedResource,
    op: &ParsedOperation,
    idx: usize,
    serde_mod: &TokenStream,
    serde_path_str: &str,
    defs: &mut Vec<TokenStream>,
    read_op_arms: &mut Vec<TokenStream>,
    post_op_arms: &mut Vec<TokenStream>,
    put_op_arms: &mut Vec<TokenStream>,
    patch_op_arms: &mut Vec<TokenStream>,
) {
    let vis = &parsed.vis;
    let struct_ident = &parsed.struct_ident;
    let core = &parsed.core_crate;
    let converter = parsed.name_converter;
    let op_name = operation_name(parsed, op, idx);
    let op_pascal = to_pascal_case(&op_name);

    if !op.normalization_groups.is_empty() {
        let dto_ident = format_ident!("{struct_ident}{op_pascal}Read");
        defs.push(generate_read_dto(
            vis,
            struct_ident,
            &dto_ident,
            &parsed.fields,
            &op.normalization_groups,
            converter,
            serde_mod,
            serde_path_str,
        ));
        let inits = read_dto_field_inits(&parsed.fields, &op.normalization_groups);
        read_op_arms.push(quote! {
            #op_name => {
                let dto = #dto_ident { #(#inits,)* };
                #core::__private::serde_json::to_value(dto).map_err(|err| {
                    #core::ApiError::internal(::std::format!(
                        "Failed to serialize resource read DTO: {err}"
                    ))
                })
            }
        });
    }

    if !op.denormalization_groups.is_empty() {
        generate_denorm_group_dto(
            parsed,
            op,
            &op_name,
            &op_pascal,
            serde_mod,
            serde_path_str,
            defs,
            post_op_arms,
            put_op_arms,
            patch_op_arms,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_denorm_group_dto(
    parsed: &ParsedResource,
    op: &ParsedOperation,
    op_name: &str,
    op_pascal: &str,
    serde_mod: &TokenStream,
    serde_path_str: &str,
    defs: &mut Vec<TokenStream>,
    post_op_arms: &mut Vec<TokenStream>,
    put_op_arms: &mut Vec<TokenStream>,
    patch_op_arms: &mut Vec<TokenStream>,
) {
    let vis = &parsed.vis;
    let struct_ident = &parsed.struct_ident;
    let core = &parsed.core_crate;
    let converter = parsed.name_converter;

    match op.kind {
        OpKind::Post => {
            let dto_ident = format_ident!("{struct_ident}{op_pascal}Write");
            defs.push(generate_write_dto(
                vis,
                struct_ident,
                &dto_ident,
                &parsed.fields,
                &op.denormalization_groups,
                converter,
                serde_mod,
                serde_path_str,
            ));
            let body = build_from_write_body(&parsed.fields, &op.denormalization_groups);
            post_op_arms.push(quote! {
                #op_name => {
                    let dto: #dto_ident = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid JSON-LD request body: {err}")
                        ))?;
                    let _ = &dto;
                    #body
                }
            });
        }
        OpKind::Put => {
            let dto_ident = format_ident!("{struct_ident}{op_pascal}Write");
            defs.push(generate_write_dto(
                vis,
                struct_ident,
                &dto_ident,
                &parsed.fields,
                &op.denormalization_groups,
                converter,
                serde_mod,
                serde_path_str,
            ));
            let stmts = build_apply_write_stmts(&parsed.fields, &op.denormalization_groups);
            put_op_arms.push(quote! {
                #op_name => {
                    let dto: #dto_ident = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid JSON-LD request body: {err}")
                        ))?;
                    let _ = &dto;
                    #(#stmts)*
                    ::core::result::Result::Ok(())
                }
            });
        }
        OpKind::Patch => {
            let dto_ident = format_ident!("{struct_ident}{op_pascal}Patch");
            defs.push(generate_patch_dto(
                vis,
                struct_ident,
                &dto_ident,
                &parsed.fields,
                &op.denormalization_groups,
                converter,
                core,
                serde_mod,
                serde_path_str,
            ));
            let stmts =
                build_apply_patch_stmts(&parsed.fields, &op.denormalization_groups, converter);
            patch_op_arms.push(quote! {
                #op_name => {
                    let dto: #dto_ident = #core::__private::serde_json::from_slice(bytes)
                        .map_err(|err| #core::ApiError::bad_request(
                            ::std::format!("Invalid merge-patch payload: {err}")
                        ))?;
                    let _ = &dto;
                    #(#stmts)*
                    ::core::result::Result::Ok(())
                }
            });
        }
        _ => {}
    }
}

pub fn subresource_vars_ident(
    parsed: &ParsedResource,
    op: &ParsedOperation,
    idx: usize,
) -> syn::Ident {
    let name = op
        .subresource_name
        .clone()
        .unwrap_or_else(|| format!("subresource_{idx}"));
    format_ident!(
        "{}{}UriVariables",
        parsed.struct_ident,
        to_pascal_case(&name)
    )
}

pub fn operation_name(parsed: &ParsedResource, op: &ParsedOperation, idx: usize) -> String {
    let short_lower = parsed.short_name.to_lowercase();
    match op.kind {
        OpKind::Get => format!("get_{short_lower}"),
        OpKind::GetCollection => format!("get_{short_lower}_collection"),
        OpKind::Post => format!("post_{short_lower}"),
        OpKind::Put => format!("put_{short_lower}"),
        OpKind::Patch => format!("patch_{short_lower}"),
        OpKind::Delete => format!("delete_{short_lower}"),
        OpKind::Subresource => {
            let suffix = op
                .subresource_name
                .clone()
                .unwrap_or_else(|| format!("subresource_{idx}"));
            format!("get_{short_lower}_{suffix}")
        }
        OpKind::Custom => {
            let suffix = op
                .subresource_name
                .clone()
                .unwrap_or_else(|| format!("custom_{idx}"));
            format!("{short_lower}_{suffix}")
        }
    }
}

fn generate_subresource_uri_vars(
    parsed: &ParsedResource,
    op: &ParsedOperation,
    idx: usize,
) -> TokenStream {
    let core = &parsed.core_crate;
    let vis = &parsed.vis;
    let ident = subresource_vars_ident(parsed, op, idx);
    let doc = format!(
        "Typed URI variables for subresource operation on [`{}`].",
        parsed.struct_ident
    );

    let field_defs: Vec<TokenStream> = op
        .uri_variables
        .iter()
        .map(|v| {
            let name = &v.ident;
            let ty = &v.ty;
            let fdoc = format!("Parsed `{name}` path segment.");
            quote! {
                #[doc = #fdoc]
                pub #name: #ty
            }
        })
        .collect();

    let parse_fields: Vec<TokenStream> = op
        .uri_variables
        .iter()
        .map(|v| {
            let name = &v.ident;
            let name_str = name.to_string();
            let ty = &v.ty;
            quote! {
                #name: {
                    let raw = segments
                        .iter()
                        .find_map(|(k, val)| if *k == #name_str { ::core::option::Option::Some(*val) } else { ::core::option::Option::None })
                        .ok_or_else(|| #core::ApiError::bad_request(::std::format!(
                            "Missing URI variable `{}`.",
                            #name_str
                        )))?;
                    <#ty as #core::ResourceId>::parse_id(raw)?
                }
            }
        })
        .collect();

    let single_body = if op.uri_variables.len() == 1 {
        let var = &op.uri_variables[0];
        let name = &var.ident;
        let ty = &var.ty;
        quote! {
            ::core::result::Result::Ok(Self {
                #name: <#ty as #core::ResourceId>::parse_id(raw)?,
            })
        }
    } else {
        quote! {
            ::core::result::Result::Err(#core::ApiError::bad_request(
                "This subresource requires multiple URI variables."
            ))
        }
    };

    quote! {
        #[doc = #doc]
        #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::cmp::PartialEq, ::core::cmp::Eq)]
        #vis struct #ident {
            #(#field_defs,)*
        }

        impl #core::UriVariables for #ident {
            fn parse_single_segment(raw: &str) -> ::core::result::Result<Self, #core::ApiError> {
                #single_body
            }

            fn parse_segments(
                segments: &[(&str, &str)],
            ) -> ::core::result::Result<Self, #core::ApiError> {
                ::core::result::Result::Ok(Self {
                    #(#parse_fields,)*
                })
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_read_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    groups: &[String],
    converter: NameConverter,
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated JSON-LD read DTO for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.in_read_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            let ty = &f.ty;
            let serialized = converter.convert(&ident.to_string());
            let field_doc = format!("Serialized `{serialized}` property.");
            quote! {
                #[doc = #field_doc]
                #[serde(rename = #serialized)]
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

#[allow(clippy::too_many_arguments)]
fn generate_write_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    groups: &[String],
    converter: NameConverter,
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated JSON-LD write DTO (`POST` / `PUT`) for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.in_write_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            let ty = &f.ty;
            let serialized = converter.convert(&ident.to_string());
            let field_doc = format!("Writable `{serialized}` property.");
            let default_attr = if f.option_inner.is_some() {
                quote!(#[serde(default)])
            } else {
                quote!()
            };
            quote! {
                #[doc = #field_doc]
                #[serde(rename = #serialized)]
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

#[allow(clippy::too_many_arguments)]
fn generate_patch_dto(
    vis: &syn::Visibility,
    struct_ident: &syn::Ident,
    dto_ident: &syn::Ident,
    fields: &[ParsedField],
    groups: &[String],
    converter: NameConverter,
    core: &Path,
    serde_mod: &TokenStream,
    serde_path_str: &str,
) -> TokenStream {
    let doc = format!("Generated RFC 7396 merge-patch DTO (`PATCH`) for [`{struct_ident}`].");
    let dto_fields: Vec<TokenStream> = fields
        .iter()
        .filter(|f| f.in_write_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            let inner_ty = f.option_inner.as_ref().unwrap_or(&f.ty);
            let serialized = converter.convert(&ident.to_string());
            let field_doc = format!("Merge-patch field for `{serialized}`.");
            quote! {
                #[doc = #field_doc]
                #[serde(default, rename = #serialized)]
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

pub fn read_dto_field_inits(fields: &[ParsedField], groups: &[String]) -> Vec<TokenStream> {
    fields
        .iter()
        .filter(|f| f.in_read_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            quote!(#ident: self.#ident.clone())
        })
        .collect()
}

pub fn build_from_write_body(fields: &[ParsedField], groups: &[String]) -> TokenStream {
    let writable: Vec<&ParsedField> = fields
        .iter()
        .filter(|f| f.in_write_groups(groups))
        .collect();
    let has_non_writable = fields.iter().any(|f| !f.in_write_groups(groups));
    let assignments: Vec<TokenStream> = writable
        .iter()
        .map(|f| {
            let ident = &f.ident;
            quote!(#ident: dto.#ident)
        })
        .collect();
    if has_non_writable {
        quote! {
            ::core::result::Result::Ok(Self {
                #(#assignments,)*
                ..::core::default::Default::default()
            })
        }
    } else {
        quote! {
            ::core::result::Result::Ok(Self {
                #(#assignments,)*
            })
        }
    }
}

pub fn build_apply_write_stmts(fields: &[ParsedField], groups: &[String]) -> Vec<TokenStream> {
    fields
        .iter()
        .filter(|f| f.in_write_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            quote!(self.#ident = dto.#ident;)
        })
        .collect()
}

pub fn build_apply_patch_stmts(
    fields: &[ParsedField],
    groups: &[String],
    converter: NameConverter,
) -> Vec<TokenStream> {
    fields
        .iter()
        .filter(|f| f.in_write_groups(groups))
        .map(|f| {
            let ident = &f.ident;
            let serialized = converter.convert(&ident.to_string());
            if f.option_inner.is_some() {
                quote!(dto.#ident.apply_to_option(&mut self.#ident);)
            } else {
                quote!(dto.#ident.apply_to(&mut self.#ident, #serialized)?;)
            }
        })
        .collect()
}

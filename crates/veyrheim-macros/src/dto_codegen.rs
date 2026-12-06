//! Code generator for `#[derive(ApiDto)]` custom operation input/output DTOs.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Fields, LitStr, Path};

use crate::codegen::{infer_property_type, option_str_tokens};
use crate::parse::{
    DetectedRelation, NameConverter, detect_relation, extract_doc_comment, extract_option_inner,
    parse_optional_bool,
};

#[derive(Default)]
struct DtoStructState {
    name: Option<String>,
    description: Option<String>,
    name_converter: NameConverter,
    explicit_validate: bool,
    core_crate: Option<Path>,
}

#[derive(Default)]
struct DtoFieldState {
    description: Option<String>,
    example: Option<String>,
    explicit_required: Option<bool>,
    explicit_nullable: Option<bool>,
    rename: Option<String>,
}

pub fn expand_api_dto(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(ApiDto)]` does not support generic DTO structs",
        ));
    }

    let named_fields = match &input.data {
        Data::Struct(data_struct) => match &data_struct.fields {
            Fields::Named(fields) => &fields.named,
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "`#[derive(ApiDto)]` requires a struct with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                input,
                "`#[derive(ApiDto)]` can only be derived on structs with named fields",
            ));
        }
    };

    let mut state = DtoStructState::default();
    let mut has_garde_attr = false;
    for attr in &input.attrs {
        if attr.path().is_ident("api") {
            parse_dto_struct_attr(attr, &mut state)?;
        } else if attr.path().is_ident("serde") {
            parse_serde_rename_all(attr, &mut state.name_converter);
        } else if attr.path().is_ident("garde") {
            has_garde_attr = true;
        }
    }

    let description = state
        .description
        .or_else(|| extract_doc_comment(&input.attrs));
    let core = state
        .core_crate
        .unwrap_or_else(|| syn::parse_quote!(::veyrheim::core));
    let struct_ident = &input.ident;
    let schema_name = state.name.unwrap_or_else(|| struct_ident.to_string());
    let description_tok = option_str_tokens(description.as_deref());

    let mut field_entries = Vec::with_capacity(named_fields.len());
    for field in named_fields {
        field_entries.push(build_dto_field_metadata(
            field,
            state.name_converter,
            &core,
            &mut has_garde_attr,
        )?);
    }

    let validate_fn = if state.explicit_validate || has_garde_attr {
        quote! {
            fn validate_dto(
                &self,
            ) -> ::core::result::Result<(), ::std::vec::Vec<#core::ConstraintViolation>> {
                #core::validate_dto_with_garde_unit(self, <Self as #core::ApiDto>::SCHEMA)
            }
        }
    } else {
        quote!()
    };

    Ok(quote! {
        impl #core::ApiDto for #struct_ident {
            const SCHEMA: &'static #core::DtoSchemaMetadata = &#core::DtoSchemaMetadata {
                name: #schema_name,
                description: #description_tok,
                fields: &[#(#field_entries),*],
            };

            #validate_fn
        }
    })
}

fn build_dto_field_metadata(
    field: &syn::Field,
    name_converter: NameConverter,
    core: &Path,
    has_garde_attr: &mut bool,
) -> syn::Result<TokenStream> {
    let ident = field
        .ident
        .as_ref()
        .ok_or_else(|| syn::Error::new_spanned(field, "expected a named struct field"))?;
    let mut fstate = DtoFieldState::default();
    for attr in &field.attrs {
        if attr.path().is_ident("api") {
            parse_dto_field_attr(attr, &mut fstate)?;
        } else if attr.path().is_ident("serde") {
            parse_serde_field_rename(attr, &mut fstate.rename);
        } else if attr.path().is_ident("garde") {
            *has_garde_attr = true;
        }
    }

    let field_name = ident.to_string();
    let serialized_name = fstate
        .rename
        .unwrap_or_else(|| name_converter.convert(&field_name));
    let option_inner = extract_option_inner(&field.ty);
    let inner_ty = option_inner.as_ref().unwrap_or(&field.ty);
    let relation = detect_relation(inner_ty);
    let prop_ty = infer_property_type(inner_ty, &relation, core);
    let nullable = fstate.explicit_nullable.unwrap_or(option_inner.is_some());
    let required = fstate.explicit_required.unwrap_or(!nullable);
    let fdesc = fstate
        .description
        .or_else(|| extract_doc_comment(&field.attrs));
    let fdesc_tok = option_str_tokens(fdesc.as_deref());
    let fexample_tok = option_str_tokens(fstate.example.as_deref());
    let target_schema = match &relation {
        DetectedRelation::Iri { target_name } | DetectedRelation::Embedded { target_name } => {
            Some(target_name.clone())
        }
        DetectedRelation::None => None,
    };
    let target_tok = option_str_tokens(target_schema.as_deref());

    Ok(quote! {
        #core::SchemaFieldMetadata {
            name: #field_name,
            serialized_name: #serialized_name,
            property_type: #prop_ty,
            required: #required,
            nullable: #nullable,
            description: #fdesc_tok,
            example: #fexample_tok,
            target_schema: #target_tok,
        }
    })
}

fn parse_dto_struct_attr(attr: &Attribute, state: &mut DtoStructState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident() else {
            return Err(meta.error("expected a simple `#[api(...)]` attribute key"));
        };
        match ident.to_string().as_str() {
            "name" | "short_name" => {
                state.name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "description" => {
                state.description = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "name_converter" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.name_converter = match lit.value().as_str() {
                    "camel_case" | "camelCase" => NameConverter::CamelCase,
                    "snake_case" | "snakeCase" => NameConverter::SnakeCase,
                    other => {
                        return Err(syn::Error::new(
                            lit.span(),
                            format!(
                                "unknown `name_converter` `{other}`; expected `\"camel_case\"` or `\"snake_case\"`"
                            ),
                        ));
                    }
                };
                Ok(())
            }
            "validate" => {
                state.explicit_validate = parse_optional_bool(&meta)?;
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
                "unknown `#[derive(ApiDto)]` struct attribute `{other}`; expected one of: \
                 `name`, `description`, `name_converter`, `validate`, `crate`"
            ))),
        }
    })
}

fn parse_dto_field_attr(attr: &Attribute, state: &mut DtoFieldState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident() else {
            return Err(meta.error("expected a field `#[api(...)]` attribute key"));
        };
        match ident.to_string().as_str() {
            "description" => {
                state.description = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "example" => {
                state.example = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "required" => {
                state.explicit_required = Some(parse_optional_bool(&meta)?);
                Ok(())
            }
            "nullable" => {
                state.explicit_nullable = Some(parse_optional_bool(&meta)?);
                Ok(())
            }
            "rename" => {
                state.rename = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            other => Err(meta.error(format!(
                "unknown `#[derive(ApiDto)]` field attribute `{other}`; expected one of: \
                 `description`, `example`, `required`, `nullable`, `rename`"
            ))),
        }
    })
}

fn skip_nested_meta_value(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(syn::Token![=]) {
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

fn parse_serde_rename_all(attr: &Attribute, converter: &mut NameConverter) {
    let _ = attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("rename_all")
            && let Ok(val) = meta.value()
            && let Ok(lit) = val.parse::<LitStr>()
        {
            match lit.value().as_str() {
                "camelCase" => *converter = NameConverter::CamelCase,
                "snake_case" => *converter = NameConverter::SnakeCase,
                _ => {}
            }
        } else {
            let _ = skip_nested_meta_value(&meta);
        }
        Ok(())
    });
}

fn parse_serde_field_rename(attr: &Attribute, rename: &mut Option<String>) {
    let _ = attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("rename")
            && let Ok(val) = meta.value()
            && let Ok(lit) = val.parse::<LitStr>()
        {
            *rename = Some(lit.value());
        } else {
            let _ = skip_nested_meta_value(&meta);
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_dto_with_all_struct_and_field_options_and_garde() {
        let input: DeriveInput = syn::parse_str(
            r#"
            /// Doc comment fallback.
            #[serde(rename_all = "snake_case", default)]
            #[api(
                name = "PublishPayload",
                name_converter = "camelCase",
                validate,
                crate = "::veyrheim_core"
            )]
            pub struct PublishInput {
                #[serde(rename = "bookTitle", default, skip_serializing_if(is_empty))]
                #[garde(length(min = 1))]
                #[api(description = "Title", example = "Dune", required = false, nullable = true)]
                pub title: String,
                #[api(rename = "authorIri")]
                pub author: Iri<Author>,
                pub publisher: Option<Embedded<Publisher>>,
                pub tags: Vec<String>,
            }
            "#,
        )
        .unwrap();

        let tokens = expand_api_dto(&input).expect("dto should expand");
        let _file: syn::File = syn::parse2(tokens.clone()).expect("valid rust");
        let s = tokens.to_string();
        assert!(s.contains("PublishPayload"));
        assert!(s.contains("Doc comment fallback."));
        assert!(s.contains("validate_dto_with_garde_unit"));
        assert!(s.contains("authorIri"));
        assert!(s.contains("Author"));
        assert!(s.contains("Publisher"));
    }

    #[test]
    fn expands_dto_with_default_facade_and_struct_garde_attr() {
        let input: DeriveInput = syn::parse_str(
            r#"
            #[garde(allow_unvalidated)]
            #[api(name_converter = "snake_case")]
            pub struct SimpleDto {
                pub item_count: i32,
            }
            "#,
        )
        .unwrap();

        let tokens = expand_api_dto(&input).expect("dto should expand");
        let _file: syn::File = syn::parse2(tokens.clone()).expect("valid rust");
        let s = tokens.to_string();
        assert!(s.contains(":: veyrheim :: core :: ApiDto"));
        assert!(s.contains("validate_dto_with_garde_unit"));
    }

    #[test]
    fn rejects_invalid_dto_inputs_and_attributes() {
        let cases = [
            "pub struct Generic<T> { pub x: T }",
            "pub struct Tuple(pub i32);",
            "pub enum NotAStruct { A }",
            r#"#[api(unknown = "x")] pub struct Bad { pub x: i32 }"#,
            r#"#[api(a::b = "x")] pub struct Bad { pub x: i32 }"#,
            r#"#[api(name_converter = "kebab-case")] pub struct Bad { pub x: i32 }"#,
            r#"pub struct Bad { #[api(unknown = "x")] pub x: i32 }"#,
            r#"pub struct Bad { #[api(a::b = "x")] pub x: i32 }"#,
        ];

        for (idx, src) in cases.iter().enumerate() {
            let input: DeriveInput = syn::parse_str(src).unwrap();
            assert!(
                expand_api_dto(&input).is_err(),
                "case {idx} should fail ApiDto expansion"
            );
        }
    }
}

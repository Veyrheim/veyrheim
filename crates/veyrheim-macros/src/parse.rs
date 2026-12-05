//! Attribute parser for `#[derive(ApiResource)]`.

use proc_macro2::Span;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Fields, GenericArgument, Ident, LitBool, LitInt, LitStr, Path,
    PathArguments, Token, Type, bracketed,
};

/// Supported Phase 1 REST operations inside `#[api(operations(...))]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    Get,
    GetCollection,
    Post,
    Patch,
    Delete,
}

impl OpKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::GetCollection => "get_collection",
            Self::Post => "post",
            Self::Patch => "patch",
            Self::Delete => "delete",
        }
    }
}

/// Parsed single operation declaration inside `#[api(operations(...))]`.
pub struct ParsedOperation {
    pub kind: OpKind,
    pub span: Span,
    pub provider: Option<SpannedType>,
    pub processor: Option<SpannedType>,
    pub summary: Option<String>,
}

/// A parsed Rust type paired with the span of its key/value attribute for accurate diagnostics.
pub struct SpannedType {
    pub ty: Type,
    pub attr_span: Span,
}

/// Parsed pagination defaults from `#[api(pagination(...))]`.
#[allow(clippy::struct_field_names)]
#[derive(Debug, Clone, Copy)]
pub struct ParsedPagination {
    pub items_per_page: u64,
    pub max_items_per_page: u64,
    pub client_items_per_page: bool,
}

impl Default for ParsedPagination {
    fn default() -> Self {
        Self {
            items_per_page: 30,
            max_items_per_page: 100,
            client_items_per_page: false,
        }
    }
}

/// Parsed property information from a resource struct field.
pub struct ParsedField {
    pub ident: Ident,
    pub ty: Type,
    pub option_inner: Option<Type>,
    pub readable: bool,
    pub writable: bool,
    pub identifier: bool,
    pub identifier_span: Option<Span>,
    pub iri: Option<String>,
    pub explicit_required: Option<bool>,
    pub explicit_nullable: Option<bool>,
}

impl ParsedField {
    pub fn is_nullable(&self) -> bool {
        self.explicit_nullable
            .unwrap_or(self.option_inner.is_some())
    }

    pub fn is_required(&self) -> bool {
        self.explicit_required
            .unwrap_or(self.writable && !self.is_nullable())
    }
}

/// Complete parsed input for `#[derive(ApiResource)]`.
pub struct ParsedResource {
    pub struct_ident: Ident,
    pub vis: syn::Visibility,
    pub core_crate: Path,
    pub short_name: String,
    pub base_path: Option<(String, Span)>,
    pub jsonld_types: Vec<String>,
    pub description: Option<String>,
    pub pagination: ParsedPagination,
    pub operations: Vec<ParsedOperation>,
    pub fields: Vec<ParsedField>,
}

pub fn parse_resource(input: &DeriveInput) -> syn::Result<ParsedResource> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(ApiResource)]` does not support generic resource structs yet",
        ));
    }

    let named_fields = match &input.data {
        Data::Struct(data_struct) => match &data_struct.fields {
            Fields::Named(fields) => &fields.named,
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "`#[derive(ApiResource)]` requires a struct with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                input,
                "`#[derive(ApiResource)]` can only be derived on structs with named fields",
            ));
        }
    };

    let mut state = StructAttrState::default();
    for attr in &input.attrs {
        if attr.path().is_ident("api") {
            parse_struct_api_attr(attr, &mut state)?;
        }
    }

    let mut fields = Vec::with_capacity(named_fields.len());
    for field in named_fields {
        fields.push(parse_field(field)?);
    }

    Ok(ParsedResource {
        struct_ident: input.ident.clone(),
        vis: input.vis.clone(),
        core_crate: state
            .core_crate
            .unwrap_or_else(|| syn::parse_quote!(::veyrheim::core)),
        short_name: state.short_name.unwrap_or_else(|| input.ident.to_string()),
        base_path: state.base_path,
        jsonld_types: state.jsonld_types,
        description: state.description,
        pagination: state.pagination,
        operations: state.operations,
        fields,
    })
}

#[derive(Default)]
struct StructAttrState {
    short_name: Option<String>,
    base_path: Option<(String, Span)>,
    jsonld_types: Vec<String>,
    description: Option<String>,
    pagination: ParsedPagination,
    operations: Vec<ParsedOperation>,
    core_crate: Option<Path>,
}

fn parse_struct_api_attr(attr: &syn::Attribute, state: &mut StructAttrState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident() else {
            return Err(meta.error("expected a simple `#[api(...)]` attribute key"));
        };
        match ident.to_string().as_str() {
            "short_name" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.short_name = Some(lit.value());
                Ok(())
            }
            "path" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.base_path = Some((lit.value(), lit.span()));
                Ok(())
            }
            "description" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.description = Some(lit.value());
                Ok(())
            }
            "types" => {
                let value = meta.value()?;
                let content;
                bracketed!(content in value);
                let parsed = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                for lit in parsed {
                    state.jsonld_types.push(lit.value());
                }
                Ok(())
            }
            "crate" => {
                let value = meta.value()?;
                let path = if value.peek(LitStr) {
                    let lit: LitStr = value.parse()?;
                    lit.parse::<Path>()?
                } else {
                    value.parse::<Path>()?
                };
                state.core_crate = Some(path);
                Ok(())
            }
            "pagination" => parse_pagination_attr(&meta, &mut state.pagination),
            "operations" => meta.parse_nested_meta(|op_meta| {
                state.operations.push(parse_operation(&op_meta)?);
                Ok(())
            }),
            other => Err(meta.error(format!(
                "unknown `#[api(...)]` resource attribute `{other}`; expected one of: \
                 `short_name`, `path`, `types`, `description`, `pagination`, `operations`, `crate`"
            ))),
        }
    })
}

fn parse_pagination_attr(
    meta: &syn::meta::ParseNestedMeta<'_>,
    pagination: &mut ParsedPagination,
) -> syn::Result<()> {
    meta.parse_nested_meta(|p| {
        let Some(key) = p.path.get_ident() else {
            return Err(p.error("expected a pagination option identifier"));
        };
        match key.to_string().as_str() {
            "items_per_page" => {
                let lit: LitInt = p.value()?.parse()?;
                pagination.items_per_page = lit.base10_parse()?;
                Ok(())
            }
            "max_items_per_page" => {
                let lit: LitInt = p.value()?.parse()?;
                pagination.max_items_per_page = lit.base10_parse()?;
                Ok(())
            }
            "client_items_per_page" => {
                let lit: LitBool = p.value()?.parse()?;
                pagination.client_items_per_page = lit.value();
                Ok(())
            }
            other => Err(p.error(format!(
                "unknown `pagination(...)` option `{other}`; expected one of: \
                 `items_per_page`, `max_items_per_page`, `client_items_per_page`"
            ))),
        }
    })
}

fn parse_operation(op_meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<ParsedOperation> {
    let Some(ident) = op_meta.path.get_ident() else {
        return Err(op_meta.error("expected an operation name inside `operations(...)`"));
    };

    let kind = match ident.to_string().as_str() {
        "get" => OpKind::Get,
        "get_collection" => OpKind::GetCollection,
        "post" => OpKind::Post,
        "patch" => OpKind::Patch,
        "delete" => OpKind::Delete,
        other => {
            return Err(op_meta.error(format!(
                "unknown operation `{other}`; expected one of: \
                 `get`, `get_collection`, `post`, `patch`, `delete`"
            )));
        }
    };

    let mut provider: Option<SpannedType> = None;
    let mut processor: Option<SpannedType> = None;
    let mut summary: Option<String> = None;

    if op_meta.input.peek(syn::token::Paren) {
        let content;
        syn::parenthesized!(content in op_meta.input);
        if !content.is_empty() {
            let parser = syn::meta::parser(|arg| {
                let Some(key) = arg.path.get_ident() else {
                    return Err(arg.error("expected an operation option identifier"));
                };
                match key.to_string().as_str() {
                    "provider" => {
                        let ty: Type = arg.value()?.parse()?;
                        provider = Some(SpannedType {
                            ty,
                            attr_span: arg.path.span(),
                        });
                        Ok(())
                    }
                    "processor" => {
                        let ty: Type = arg.value()?.parse()?;
                        processor = Some(SpannedType {
                            ty,
                            attr_span: arg.path.span(),
                        });
                        Ok(())
                    }
                    "summary" => {
                        let lit: LitStr = arg.value()?.parse()?;
                        summary = Some(lit.value());
                        Ok(())
                    }
                    other => Err(arg.error(format!(
                        "unknown option `{other}` on `{}` operation; expected one of: \
                         `provider`, `processor`, `summary`",
                        kind.as_str()
                    ))),
                }
            });
            syn::parse::Parser::parse2(parser, content.parse()?)?;
        }
    }

    Ok(ParsedOperation {
        kind,
        span: ident.span(),
        provider,
        processor,
        summary,
    })
}

fn parse_field(field: &syn::Field) -> syn::Result<ParsedField> {
    let ident = field
        .ident
        .clone()
        .ok_or_else(|| syn::Error::new_spanned(field, "expected a named struct field"))?;

    let mut readable = false;
    let mut writable = false;
    let mut identifier = false;
    let mut identifier_span = None;
    let mut iri: Option<String> = None;
    let mut explicit_required: Option<bool> = None;
    let mut explicit_nullable: Option<bool> = None;

    for attr in &field.attrs {
        if !attr.path().is_ident("api") {
            continue;
        }

        attr.parse_nested_meta(|meta| {
            let Some(key) = meta.path.get_ident() else {
                return Err(meta.error("expected a field `#[api(...)]` attribute key"));
            };
            match key.to_string().as_str() {
                "read" => {
                    readable = true;
                    Ok(())
                }
                "write" => {
                    writable = true;
                    Ok(())
                }
                "identifier" => {
                    identifier = true;
                    identifier_span = Some(key.span());
                    Ok(())
                }
                "iri" => {
                    let lit: LitStr = meta.value()?.parse()?;
                    iri = Some(lit.value());
                    Ok(())
                }
                "required" => {
                    if meta.input.peek(Token![=]) {
                        let lit: LitBool = meta.value()?.parse()?;
                        explicit_required = Some(lit.value());
                    } else {
                        explicit_required = Some(true);
                    }
                    Ok(())
                }
                "nullable" => {
                    if meta.input.peek(Token![=]) {
                        let lit: LitBool = meta.value()?.parse()?;
                        explicit_nullable = Some(lit.value());
                    } else {
                        explicit_nullable = Some(true);
                    }
                    Ok(())
                }
                other => Err(meta.error(format!(
                    "unknown field attribute `#[api({other})]`; expected one of: \
                     `read`, `write`, `identifier`, `iri`, `required`, `nullable`"
                ))),
            }
        })?;
    }

    let option_inner = extract_option_inner(&field.ty);

    Ok(ParsedField {
        ident,
        ty: field.ty.clone(),
        option_inner,
        readable,
        writable,
        identifier,
        identifier_span,
        iri,
        explicit_required,
        explicit_nullable,
    })
}

/// If `ty` is `Option<T>` (or `std::option::Option<T>` / `core::option::Option<T>`), returns `T`.
fn extract_option_inner(ty: &Type) -> Option<Type> {
    let Type::Path(type_path) = ty else {
        return None;
    };
    if type_path.qself.is_some() {
        return None;
    }
    let last = type_path.path.segments.last()?;
    if last.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    match args.args.first()? {
        GenericArgument::Type(inner) => Some(inner.clone()),
        _ => None,
    }
}

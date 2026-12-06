//! Attribute parser for `#[derive(ApiResource)]`.

use proc_macro2::Span;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Fields, GenericArgument, Ident, LitBool, LitInt, LitStr, Path,
    PathArguments, Token, Type, bracketed, parenthesized,
};

use crate::security_expr::{ParsedSecurityExpr, parse_security_expr};

/// Supported REST operations inside `#[api(operations(...))]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    Get,
    GetCollection,
    Post,
    Put,
    Patch,
    Delete,
    Subresource,
    Custom,
}

impl OpKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::GetCollection => "get_collection",
            Self::Post => "post",
            Self::Put => "put",
            Self::Patch => "patch",
            Self::Delete => "delete",
            Self::Subresource => "subresource",
            Self::Custom => "custom",
        }
    }
}

/// Resource property name conversion strategy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum NameConverter {
    /// Preserves Rust `snake_case` field identifiers.
    #[default]
    SnakeCase,
    /// Converts `snake_case` field identifiers to `camelCase`.
    CamelCase,
}

impl NameConverter {
    pub fn convert(self, input: &str) -> String {
        match self {
            Self::SnakeCase => input.to_owned(),
            Self::CamelCase => snake_to_camel(input),
        }
    }
}

/// Parsed URI variable declaration `name: Type` inside `subresource(uri_variables(...))`.
pub struct ParsedUriVar {
    pub ident: Ident,
    pub ty: Type,
}

/// Parsed single operation declaration inside `#[api(operations(...))]`.
#[allow(clippy::struct_excessive_bools)]
pub struct ParsedOperation {
    pub kind: OpKind,
    pub span: Span,
    pub provider: Option<SpannedType>,
    pub processor: Option<SpannedType>,
    pub input: Option<SpannedType>,
    pub output: Option<SpannedType>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub tag: Option<String>,
    pub status_code: Option<(u16, Span)>,
    pub deprecated: bool,
    pub deprecation_reason: Option<String>,
    pub sunset: Option<String>,
    pub validation_groups: Vec<String>,
    pub normalization_groups: Vec<String>,
    pub denormalization_groups: Vec<String>,
    /// Subresource or custom operation name.
    pub subresource_name: Option<String>,
    /// Subresource or custom operation URI path.
    pub subresource_path: Option<(String, Span)>,
    /// HTTP method for `custom(...)` operations (`"GET"`, `"POST"`, `"PUT"`, `"PATCH"`, `"DELETE"`).
    pub custom_method: Option<(String, Span)>,
    pub uri_variables: Vec<ParsedUriVar>,
    /// Security rule evaluated before execution (and post-read on `GET`).
    pub security: Option<ParsedSecurityExpr>,
    /// Security rule evaluated after denormalization (with `object` and `previous_data`).
    pub security_post_denormalize: Option<ParsedSecurityExpr>,
    pub security_message: Option<String>,
    pub security_fn: Option<Path>,
    pub security_post_denormalize_fn: Option<Path>,
    /// Asynchronous message-queue dispatch flag (defaults status to `202 Accepted`).
    pub messenger: bool,
    /// Optional operation-level HTTP caching directives.
    pub cache_headers: Option<ParsedCacheHeaders>,
}

/// A parsed Rust type paired with the span of its key attribute for accurate diagnostics.
#[derive(Clone)]
pub struct SpannedType {
    pub ty: Type,
    pub attr_span: Span,
}

/// Parsed HTTP cache header directives from `#[api(cache)]` or `#[api(cache(...))]`.
#[derive(Debug, Clone)]
pub struct ParsedCacheHeaders {
    pub max_age: Option<u32>,
    pub shared_max_age: Option<u32>,
    pub stale_while_revalidate: Option<u32>,
    pub stale_if_error: Option<u32>,
    pub public: Option<bool>,
    pub vary: Vec<String>,
    pub etag: bool,
}

impl Default for ParsedCacheHeaders {
    fn default() -> Self {
        Self {
            max_age: None,
            shared_max_age: None,
            stale_while_revalidate: None,
            stale_if_error: None,
            public: None,
            vary: vec!["Accept".to_owned(), "Authorization".to_owned()],
            etag: true,
        }
    }
}

/// Parsed pagination defaults from `#[api(pagination(...))]`.
#[allow(clippy::struct_field_names, clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub struct ParsedPagination {
    pub items_per_page: u64,
    pub max_items_per_page: u64,
    pub client_items_per_page: bool,
    pub partial: bool,
    pub client_partial: bool,
    pub cursor: bool,
}

impl Default for ParsedPagination {
    fn default() -> Self {
        Self {
            items_per_page: 30,
            max_items_per_page: 100,
            client_items_per_page: false,
            partial: false,
            client_partial: false,
            cursor: false,
        }
    }
}

/// Parsed sort direction for `#[api(order(field = "asc"))]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedSortDir {
    Asc,
    Desc,
}

/// Parsed search strategy for `filter(search = "...")`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedSearchStrategy {
    Exact,
    Partial,
    Start,
    End,
    WordStart,
}

/// Parsed null management mode for `filter(date = "...")`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ParsedDateNulls {
    #[default]
    ExcludeNull,
    IncludeNullBefore,
    IncludeNullAfter,
}

/// Parsed filter kind on a field or related property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedFilterKind {
    Search {
        strategy: ParsedSearchStrategy,
        case_insensitive: bool,
    },
    Exact,
    Range,
    Date {
        nulls: ParsedDateNulls,
    },
    Boolean,
    Numeric,
    Exists,
}

/// Struct-level `#[api(related_filter(...))]` declaration.
pub struct ParsedRelatedFilter {
    pub path: String,
    pub span: Span,
    pub kind: ParsedFilterKind,
}

/// Struct-level `#[api(custom_filter(name = "...", filter = Type))]` declaration.
pub struct ParsedCustomFilter {
    pub name: Ident,
    pub filter_ty: Type,
}

/// Detected relation wrapper (`Iri<T>` or `Embedded<T>`).
#[derive(Clone)]
pub enum DetectedRelation {
    None,
    Iri { target_name: String },
    Embedded { target_name: String },
}

/// Parsed property information from a resource struct field.
#[allow(clippy::struct_excessive_bools)]
pub struct ParsedField {
    pub ident: Ident,
    pub ty: Type,
    pub option_inner: Option<Type>,
    pub relation: DetectedRelation,
    pub readable: bool,
    pub writable: bool,
    pub identifier: bool,
    pub identifier_span: Option<Span>,
    pub iri: Option<String>,
    pub explicit_required: Option<bool>,
    pub explicit_nullable: Option<bool>,
    pub sortable: bool,
    pub filters: Vec<(ParsedFilterKind, Span)>,
    pub read_groups: Vec<String>,
    pub write_groups: Vec<String>,
    pub max_depth: Option<usize>,
    pub security: Option<ParsedSecurityExpr>,
    pub description: Option<String>,
    pub example: Option<String>,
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

    pub fn is_readable(&self) -> bool {
        self.readable || !self.read_groups.is_empty()
    }

    pub fn is_writable(&self) -> bool {
        self.writable || !self.write_groups.is_empty()
    }

    pub fn in_read_groups(&self, groups: &[String]) -> bool {
        if groups.is_empty() {
            return self.is_readable();
        }
        self.read_groups.iter().any(|g| groups.contains(g))
    }

    pub fn in_write_groups(&self, groups: &[String]) -> bool {
        if groups.is_empty() {
            return self.is_writable();
        }
        self.write_groups.iter().any(|g| groups.contains(g))
    }
}

/// Detected `garde` validation wiring mode on the struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationMode {
    None,
    GardeUnit,
    GardeContext,
}

/// Complete parsed input for `#[derive(ApiResource)]`.
pub struct ParsedResource {
    pub struct_ident: Ident,
    pub vis: syn::Visibility,
    pub uses_default_facade: bool,
    pub core_crate: Path,
    pub short_name: String,
    pub base_path: Option<(String, Span)>,
    pub jsonld_types: Vec<String>,
    pub description: Option<String>,
    pub tag: Option<String>,
    pub pagination: ParsedPagination,
    pub default_order: Vec<(String, ParsedSortDir, Span)>,
    pub name_converter: NameConverter,
    pub property_filter_enabled: bool,
    pub max_depth: Option<usize>,
    pub security: Option<ParsedSecurityExpr>,
    pub cache_headers: Option<ParsedCacheHeaders>,
    pub validation_mode: ValidationMode,
    pub related_filters: Vec<ParsedRelatedFilter>,
    pub custom_filters: Vec<ParsedCustomFilter>,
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
    let mut has_garde_attr = false;
    let mut has_garde_context = false;

    for attr in &input.attrs {
        if attr.path().is_ident("api") {
            parse_struct_api_attr(attr, &mut state)?;
        } else if attr.path().is_ident("garde") {
            has_garde_attr = true;
            if attr_contains_garde_context(attr) {
                has_garde_context = true;
            }
        }
    }

    let mut fields = Vec::with_capacity(named_fields.len());
    for field in named_fields {
        if field.attrs.iter().any(|a| a.path().is_ident("garde")) {
            has_garde_attr = true;
        }
        fields.push(parse_field(field)?);
    }

    let validation_mode = if has_garde_context {
        ValidationMode::GardeContext
    } else if state.explicit_validate || has_garde_attr {
        ValidationMode::GardeUnit
    } else {
        ValidationMode::None
    };

    let uses_default_facade = state.core_crate.is_none();
    apply_resource_defaults(&mut state);
    let description = state
        .description
        .or_else(|| extract_doc_comment(&input.attrs));

    Ok(ParsedResource {
        struct_ident: input.ident.clone(),
        vis: input.vis.clone(),
        uses_default_facade,
        core_crate: state
            .core_crate
            .unwrap_or_else(|| syn::parse_quote!(::veyrheim::core)),
        short_name: state.short_name.unwrap_or_else(|| input.ident.to_string()),
        base_path: state.base_path,
        jsonld_types: state.jsonld_types,
        description,
        tag: state.tag,
        pagination: state.pagination,
        default_order: state.default_order,
        name_converter: state.name_converter,
        property_filter_enabled: state.property_filter_enabled,
        max_depth: state.max_depth,
        security: state.security,
        cache_headers: state.cache_headers,
        validation_mode,
        related_filters: state.related_filters,
        custom_filters: state.custom_filters,
        operations: state.operations,
        fields,
    })
}

fn apply_resource_defaults(state: &mut StructAttrState) {
    for op in &mut state.operations {
        if op.provider.is_none()
            && matches!(
                op.kind,
                OpKind::Get | OpKind::GetCollection | OpKind::Put | OpKind::Patch | OpKind::Delete
            )
            && let Some(default_prov) = &state.default_provider
        {
            op.provider = Some(default_prov.clone());
        }
        if op.processor.is_none()
            && matches!(
                op.kind,
                OpKind::Post | OpKind::Put | OpKind::Patch | OpKind::Delete
            )
            && let Some(default_proc) = &state.default_processor
        {
            op.processor = Some(default_proc.clone());
        }
        if op.security.is_none()
            && let Some(default_sec) = &state.security
        {
            op.security = Some(default_sec.clone());
        }
        if op.security_message.is_none()
            && let Some(default_msg) = &state.security_message
        {
            op.security_message = Some(default_msg.clone());
        }
        if op.cache_headers.is_none()
            && let Some(default_cache) = &state.cache_headers
        {
            op.cache_headers = Some(default_cache.clone());
        }
    }
}

fn attr_contains_garde_context(attr: &syn::Attribute) -> bool {
    let mut found = false;
    let _ = attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("context") {
            found = true;
        }
        if meta.input.peek(syn::token::Paren) {
            let content;
            let _ = parenthesized!(content in meta.input);
            let _: proc_macro2::TokenStream = content.parse()?;
        }
        Ok(())
    });
    found
}

#[derive(Default)]
struct StructAttrState {
    short_name: Option<String>,
    base_path: Option<(String, Span)>,
    jsonld_types: Vec<String>,
    description: Option<String>,
    tag: Option<String>,
    pagination: ParsedPagination,
    default_order: Vec<(String, ParsedSortDir, Span)>,
    name_converter: NameConverter,
    property_filter_enabled: bool,
    max_depth: Option<usize>,
    explicit_validate: bool,
    default_provider: Option<SpannedType>,
    default_processor: Option<SpannedType>,
    security: Option<ParsedSecurityExpr>,
    security_message: Option<String>,
    cache_headers: Option<ParsedCacheHeaders>,
    related_filters: Vec<ParsedRelatedFilter>,
    custom_filters: Vec<ParsedCustomFilter>,
    operations: Vec<ParsedOperation>,
    core_crate: Option<Path>,
}

fn parse_struct_api_attr(attr: &syn::Attribute, state: &mut StructAttrState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(ident) = meta.path.get_ident() else {
            return Err(meta.error("expected a simple `#[api(...)]` attribute key"));
        };
        let key = ident.to_string();
        if parse_struct_core_meta(&key, &meta, state)? {
            return Ok(());
        }
        match key.as_str() {
            "provider" => {
                state.default_provider = Some(SpannedType {
                    ty: meta.value()?.parse()?,
                    attr_span: meta.path.span(),
                });
                Ok(())
            }
            "processor" => {
                state.default_processor = Some(SpannedType {
                    ty: meta.value()?.parse()?,
                    attr_span: meta.path.span(),
                });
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
                state.cache_headers = parse_cache_attr(&meta)?;
                Ok(())
            }
            "pagination" => parse_pagination_attr(&meta, &mut state.pagination),
            "order" => parse_order_attr(&meta, &mut state.default_order),
            "related_filter" => {
                state.related_filters.push(parse_related_filter(&meta)?);
                Ok(())
            }
            "custom_filter" => {
                state.custom_filters.push(parse_custom_filter(&meta)?);
                Ok(())
            }
            "operations" => meta.parse_nested_meta(|op_meta| {
                state.operations.push(parse_operation(&op_meta)?);
                Ok(())
            }),
            other => Err(meta.error(format!(
                "unknown `#[api(...)]` resource attribute `{other}`; expected one of: \
                 `short_name`, `path`, `types`, `description`, `tag`, `provider`, `processor`, \
                 `security`, `security_message`, `cache`, `pagination`, `order`, \
                 `name_converter`, `property_filter`, `max_depth`, `validate`, `related_filter`, \
                 `custom_filter`, `operations`, `crate`"
            ))),
        }
    })
}

fn parse_struct_core_meta(
    key: &str,
    meta: &syn::meta::ParseNestedMeta<'_>,
    state: &mut StructAttrState,
) -> syn::Result<bool> {
    match key {
        "short_name" => state.short_name = Some(meta.value()?.parse::<LitStr>()?.value()),
        "path" => {
            let lit: LitStr = meta.value()?.parse()?;
            state.base_path = Some((lit.value(), lit.span()));
        }
        "description" => state.description = Some(meta.value()?.parse::<LitStr>()?.value()),
        "tag" => state.tag = Some(meta.value()?.parse::<LitStr>()?.value()),
        "types" => state.jsonld_types.extend(parse_string_array(meta)?),
        "crate" => {
            let value = meta.value()?;
            let path = if value.peek(LitStr) {
                value.parse::<LitStr>()?.parse::<Path>()?
            } else {
                value.parse::<Path>()?
            };
            state.core_crate = Some(path);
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
        }
        "property_filter" => state.property_filter_enabled = parse_optional_bool(meta)?,
        "max_depth" => state.max_depth = Some(meta.value()?.parse::<LitInt>()?.base10_parse()?),
        "validate" => state.explicit_validate = parse_optional_bool(meta)?,
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) fn parse_cache_attr(
    meta: &syn::meta::ParseNestedMeta<'_>,
) -> syn::Result<Option<ParsedCacheHeaders>> {
    if meta.input.peek(Token![=]) {
        let enabled = meta.value()?.parse::<LitBool>()?.value();
        return Ok(enabled.then(ParsedCacheHeaders::default));
    }
    if !meta.input.peek(syn::token::Paren) {
        return Ok(Some(ParsedCacheHeaders::default()));
    }
    let mut cfg = ParsedCacheHeaders::default();
    meta.parse_nested_meta(|arg| {
        let Some(key) = arg.path.get_ident() else {
            return Err(arg.error("expected a `cache(...)` option identifier"));
        };
        match key.to_string().as_str() {
            "max_age" => {
                cfg.max_age = Some(arg.value()?.parse::<LitInt>()?.base10_parse()?);
                Ok(())
            }
            "shared_max_age" => {
                cfg.shared_max_age = Some(arg.value()?.parse::<LitInt>()?.base10_parse()?);
                Ok(())
            }
            "stale_while_revalidate" => {
                cfg.stale_while_revalidate = Some(arg.value()?.parse::<LitInt>()?.base10_parse()?);
                Ok(())
            }
            "stale_if_error" => {
                cfg.stale_if_error = Some(arg.value()?.parse::<LitInt>()?.base10_parse()?);
                Ok(())
            }
            "public" => {
                cfg.public = Some(parse_optional_bool(&arg)?);
                Ok(())
            }
            "vary" => {
                cfg.vary = parse_string_array(&arg)?;
                Ok(())
            }
            "etag" => {
                cfg.etag = parse_optional_bool(&arg)?;
                Ok(())
            }
            other => Err(arg.error(format!(
                "unknown `cache(...)` option `{other}`; expected one of: \
                 `max_age`, `shared_max_age`, `stale_while_revalidate`, `stale_if_error`, \
                 `public`, `vary`, `etag`"
            ))),
        }
    })?;
    Ok(Some(cfg))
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
                pagination.items_per_page = p.value()?.parse::<LitInt>()?.base10_parse()?;
                Ok(())
            }
            "max_items_per_page" => {
                pagination.max_items_per_page = p.value()?.parse::<LitInt>()?.base10_parse()?;
                Ok(())
            }
            "client_items_per_page" => {
                pagination.client_items_per_page = p.value()?.parse::<LitBool>()?.value();
                Ok(())
            }
            "partial" => {
                pagination.partial = p.value()?.parse::<LitBool>()?.value();
                Ok(())
            }
            "client_partial" => {
                pagination.client_partial = p.value()?.parse::<LitBool>()?.value();
                Ok(())
            }
            "cursor" => {
                pagination.cursor = p.value()?.parse::<LitBool>()?.value();
                Ok(())
            }
            other => Err(p.error(format!(
                "unknown `pagination(...)` option `{other}`; expected one of: \
                 `items_per_page`, `max_items_per_page`, `client_items_per_page`, \
                 `partial`, `client_partial`, `cursor`"
            ))),
        }
    })
}

fn parse_order_attr(
    meta: &syn::meta::ParseNestedMeta<'_>,
    out: &mut Vec<(String, ParsedSortDir, Span)>,
) -> syn::Result<()> {
    meta.parse_nested_meta(|entry| {
        let Some(field) = entry.path.get_ident() else {
            return Err(entry.error("expected a field identifier inside `order(...)`"));
        };
        let lit: LitStr = entry.value()?.parse()?;
        let dir = match lit.value().to_ascii_lowercase().as_str() {
            "asc" => ParsedSortDir::Asc,
            "desc" => ParsedSortDir::Desc,
            other => {
                return Err(syn::Error::new(
                    lit.span(),
                    format!("invalid order direction `{other}`; expected `\"asc\"` or `\"desc\"`"),
                ));
            }
        };
        out.push((field.to_string(), dir, field.span()));
        Ok(())
    })
}

fn parse_related_filter(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<ParsedRelatedFilter> {
    let mut path: Option<(String, Span)> = None;
    let mut kind_str: Option<(String, Span)> = None;
    let mut strategy_str: Option<(String, Span)> = None;
    let mut case_insensitive = false;
    let mut nulls = ParsedDateNulls::ExcludeNull;

    meta.parse_nested_meta(|arg| {
        let Some(key) = arg.path.get_ident() else {
            return Err(arg.error("expected a `related_filter(...)` option"));
        };
        match key.to_string().as_str() {
            "path" => {
                let lit: LitStr = arg.value()?.parse()?;
                path = Some((lit.value(), lit.span()));
                Ok(())
            }
            "kind" => {
                let lit: LitStr = arg.value()?.parse()?;
                kind_str = Some((lit.value(), lit.span()));
                Ok(())
            }
            "strategy" => {
                let lit: LitStr = arg.value()?.parse()?;
                strategy_str = Some((lit.value(), lit.span()));
                Ok(())
            }
            "case_insensitive" => {
                case_insensitive = parse_optional_bool(&arg)?;
                Ok(())
            }
            "nulls" => {
                let lit: LitStr = arg.value()?.parse()?;
                nulls = parse_date_nulls_lit(&lit)?;
                Ok(())
            }
            other => Err(arg.error(format!(
                "unknown `related_filter(...)` option `{other}`; expected one of: \
                 `path`, `kind`, `strategy`, `case_insensitive`, `nulls`"
            ))),
        }
    })?;

    let (path, span) = path.ok_or_else(|| {
        syn::Error::new(
            meta.path.span(),
            "`related_filter(...)` requires `path = \"relation.field\"`",
        )
    })?;

    let kind = match kind_str.as_ref().map(|(s, _)| s.as_str()) {
        Some("search") | None => {
            let strategy = if let Some((s, sp)) = &strategy_str {
                parse_search_strategy_str(s, *sp)?
            } else {
                ParsedSearchStrategy::Exact
            };
            ParsedFilterKind::Search {
                strategy,
                case_insensitive,
            }
        }
        Some("exact") => ParsedFilterKind::Exact,
        Some("range") => ParsedFilterKind::Range,
        Some("date") => ParsedFilterKind::Date { nulls },
        Some("boolean") => ParsedFilterKind::Boolean,
        Some("numeric") => ParsedFilterKind::Numeric,
        Some("exists") => ParsedFilterKind::Exists,
        Some(other) => {
            let sp = kind_str.as_ref().map_or(span, |(_, s)| *s);
            return Err(syn::Error::new(
                sp,
                format!(
                    "unknown `related_filter` kind `{other}`; expected one of: \
                     `search`, `exact`, `range`, `date`, `boolean`, `numeric`, `exists`"
                ),
            ));
        }
    };

    Ok(ParsedRelatedFilter { path, span, kind })
}

fn parse_custom_filter(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<ParsedCustomFilter> {
    let mut name: Option<Ident> = None;
    let mut filter_ty: Option<Type> = None;

    meta.parse_nested_meta(|arg| {
        let Some(key) = arg.path.get_ident() else {
            return Err(arg.error("expected a `custom_filter(...)` option"));
        };
        match key.to_string().as_str() {
            "name" => {
                let value = arg.value()?;
                if value.peek(LitStr) {
                    let lit: LitStr = value.parse()?;
                    name = Some(Ident::new(&lit.value(), lit.span()));
                } else {
                    name = Some(value.parse::<Ident>()?);
                }
                Ok(())
            }
            "filter" => {
                filter_ty = Some(arg.value()?.parse::<Type>()?);
                Ok(())
            }
            other => Err(arg.error(format!(
                "unknown `custom_filter(...)` option `{other}`; expected `name` and `filter`"
            ))),
        }
    })?;

    Ok(ParsedCustomFilter {
        name: name.ok_or_else(|| {
            syn::Error::new(
                meta.path.span(),
                "`custom_filter(...)` requires `name = ...`",
            )
        })?,
        filter_ty: filter_ty.ok_or_else(|| {
            syn::Error::new(
                meta.path.span(),
                "`custom_filter(...)` requires `filter = <Type>`",
            )
        })?,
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
        "put" => OpKind::Put,
        "patch" => OpKind::Patch,
        "delete" => OpKind::Delete,
        "subresource" => OpKind::Subresource,
        "custom" => OpKind::Custom,
        other => {
            return Err(op_meta.error(format!(
                "unknown operation `{other}`; expected one of: \
                 `get`, `get_collection`, `post`, `put`, `patch`, `delete`, `subresource`, `custom`"
            )));
        }
    };

    let mut op = ParsedOperation {
        kind,
        span: ident.span(),
        provider: None,
        processor: None,
        input: None,
        output: None,
        summary: None,
        description: None,
        tag: None,
        status_code: None,
        deprecated: false,
        deprecation_reason: None,
        sunset: None,
        validation_groups: Vec::new(),
        normalization_groups: Vec::new(),
        denormalization_groups: Vec::new(),
        subresource_name: None,
        subresource_path: None,
        custom_method: None,
        uri_variables: Vec::new(),
        security: None,
        security_post_denormalize: None,
        security_message: None,
        security_fn: None,
        security_post_denormalize_fn: None,
        messenger: false,
        cache_headers: None,
    };

    if op_meta.input.peek(syn::token::Paren) {
        let content;
        parenthesized!(content in op_meta.input);
        if !content.is_empty() {
            parse_operation_args(&content, &mut op)?;
        }
    }

    Ok(op)
}

fn parse_operation_args(
    content: &syn::parse::ParseBuffer<'_>,
    op: &mut ParsedOperation,
) -> syn::Result<()> {
    let parser = syn::meta::parser(|arg| parse_single_operation_arg(&arg, op));
    syn::parse::Parser::parse2(parser, content.parse()?)
}

fn parse_single_operation_arg(
    arg: &syn::meta::ParseNestedMeta<'_>,
    op: &mut ParsedOperation,
) -> syn::Result<()> {
    let Some(key) = arg.path.get_ident() else {
        return Err(arg.error("expected an operation option identifier"));
    };
    let key_str = key.to_string();
    if parse_operation_security_and_meta(&key_str, arg, op)? {
        return Ok(());
    }
    let kind_name = op.kind.as_str();
    match key_str.as_str() {
        "provider" => {
            op.provider = Some(SpannedType {
                ty: arg.value()?.parse()?,
                attr_span: arg.path.span(),
            });
            Ok(())
        }
        "processor" => {
            op.processor = Some(SpannedType {
                ty: arg.value()?.parse()?,
                attr_span: arg.path.span(),
            });
            Ok(())
        }
        "input" => {
            op.input = Some(SpannedType {
                ty: arg.value()?.parse()?,
                attr_span: arg.path.span(),
            });
            Ok(())
        }
        "output" => {
            op.output = Some(SpannedType {
                ty: arg.value()?.parse()?,
                attr_span: arg.path.span(),
            });
            Ok(())
        }
        "name" if matches!(op.kind, OpKind::Subresource | OpKind::Custom) => {
            op.subresource_name = Some(arg.value()?.parse::<LitStr>()?.value());
            Ok(())
        }
        "path" if matches!(op.kind, OpKind::Subresource | OpKind::Custom) => {
            let lit: LitStr = arg.value()?.parse()?;
            op.subresource_path = Some((lit.value(), lit.span()));
            Ok(())
        }
        "method" if op.kind == OpKind::Custom => {
            let lit: LitStr = arg.value()?.parse()?;
            op.custom_method = Some((lit.value(), lit.span()));
            Ok(())
        }
        "uri_variables" if matches!(op.kind, OpKind::Subresource | OpKind::Custom) => {
            parse_uri_variables_list(arg, &mut op.uri_variables)
        }
        other => Err(arg.error(format!(
            "unknown option `{other}` on `{kind_name}` operation"
        ))),
    }
}

fn parse_operation_security_and_meta(
    key: &str,
    arg: &syn::meta::ParseNestedMeta<'_>,
    op: &mut ParsedOperation,
) -> syn::Result<bool> {
    match key {
        "summary" => op.summary = Some(arg.value()?.parse::<LitStr>()?.value()),
        "description" => op.description = Some(arg.value()?.parse::<LitStr>()?.value()),
        "tag" => op.tag = Some(arg.value()?.parse::<LitStr>()?.value()),
        "status" => {
            let lit: LitInt = arg.value()?.parse()?;
            op.status_code = Some((lit.base10_parse()?, lit.span()));
        }
        "deprecated" => parse_deprecated_arg(arg, op)?,
        "sunset" => op.sunset = Some(arg.value()?.parse::<LitStr>()?.value()),
        "validation_groups" => op.validation_groups = parse_string_array(arg)?,
        "normalization_groups" => op.normalization_groups = parse_string_array(arg)?,
        "denormalization_groups" => op.denormalization_groups = parse_string_array(arg)?,
        "security" => {
            let lit: LitStr = arg.value()?.parse()?;
            op.security = Some(parse_security_expr(&lit.value(), lit.span())?);
        }
        "security_post_denormalize" => {
            let lit: LitStr = arg.value()?.parse()?;
            op.security_post_denormalize = Some(parse_security_expr(&lit.value(), lit.span())?);
        }
        "security_message" => op.security_message = Some(arg.value()?.parse::<LitStr>()?.value()),
        "security_fn" => op.security_fn = Some(arg.value()?.parse::<Path>()?),
        "security_post_denormalize_fn" => {
            op.security_post_denormalize_fn = Some(arg.value()?.parse::<Path>()?);
        }
        "messenger" => op.messenger = parse_optional_bool(arg)?,
        "cache" => op.cache_headers = parse_cache_attr(arg)?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_deprecated_arg(
    arg: &syn::meta::ParseNestedMeta<'_>,
    op: &mut ParsedOperation,
) -> syn::Result<()> {
    if arg.input.peek(Token![=]) {
        let val = arg.value()?;
        if val.peek(LitBool) {
            op.deprecated = val.parse::<LitBool>()?.value();
        } else {
            op.deprecated = true;
            op.deprecation_reason = Some(val.parse::<LitStr>()?.value());
        }
    } else {
        op.deprecated = true;
    }
    Ok(())
}

fn parse_uri_variables_list(
    arg: &syn::meta::ParseNestedMeta<'_>,
    out: &mut Vec<ParsedUriVar>,
) -> syn::Result<()> {
    let content;
    parenthesized!(content in arg.input);
    while !content.is_empty() {
        let ident: Ident = content.parse()?;
        let _: Token![:] = content.parse()?;
        let ty: Type = content.parse()?;
        out.push(ParsedUriVar { ident, ty });
        if content.peek(Token![,]) {
            let _: Token![,] = content.parse()?;
        }
    }
    Ok(())
}

fn parse_field(field: &syn::Field) -> syn::Result<ParsedField> {
    let ident = field
        .ident
        .clone()
        .ok_or_else(|| syn::Error::new_spanned(field, "expected a named struct field"))?;

    let mut state = FieldAttrState::default();
    for attr in &field.attrs {
        if attr.path().is_ident("api") {
            parse_field_api_attr(attr, &mut state)?;
        }
    }

    let option_inner = extract_option_inner(&field.ty);
    let inner_ref = option_inner.as_ref().unwrap_or(&field.ty);
    let relation = detect_relation(inner_ref);
    let description = state
        .description
        .or_else(|| extract_doc_comment(&field.attrs));

    Ok(ParsedField {
        ident,
        ty: field.ty.clone(),
        option_inner,
        relation,
        readable: state.readable,
        writable: state.writable,
        identifier: state.identifier,
        identifier_span: state.identifier_span,
        iri: state.iri,
        explicit_required: state.explicit_required,
        explicit_nullable: state.explicit_nullable,
        sortable: state.sortable,
        filters: state.filters,
        read_groups: state.read_groups,
        write_groups: state.write_groups,
        max_depth: state.max_depth,
        security: state.security,
        description,
        example: state.example,
    })
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct FieldAttrState {
    readable: bool,
    writable: bool,
    identifier: bool,
    identifier_span: Option<Span>,
    iri: Option<String>,
    explicit_required: Option<bool>,
    explicit_nullable: Option<bool>,
    sortable: bool,
    filters: Vec<(ParsedFilterKind, Span)>,
    read_groups: Vec<String>,
    write_groups: Vec<String>,
    max_depth: Option<usize>,
    security: Option<ParsedSecurityExpr>,
    description: Option<String>,
    example: Option<String>,
}

fn parse_field_api_attr(attr: &syn::Attribute, state: &mut FieldAttrState) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        let Some(key) = meta.path.get_ident() else {
            return Err(meta.error("expected a field `#[api(...)]` attribute key"));
        };
        match key.to_string().as_str() {
            "read" => {
                state.readable = true;
                Ok(())
            }
            "write" => {
                state.writable = true;
                Ok(())
            }
            "identifier" => {
                state.identifier = true;
                state.identifier_span = Some(key.span());
                Ok(())
            }
            "iri" => {
                state.iri = Some(meta.value()?.parse::<LitStr>()?.value());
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
            "sortable" => {
                state.sortable = parse_optional_bool(&meta)?;
                Ok(())
            }
            "max_depth" => {
                state.max_depth = Some(meta.value()?.parse::<LitInt>()?.base10_parse()?);
                Ok(())
            }
            "security" => {
                let lit: LitStr = meta.value()?.parse()?;
                state.security = Some(parse_security_expr(&lit.value(), lit.span())?);
                Ok(())
            }
            "description" => {
                state.description = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "example" => {
                state.example = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            }
            "groups" => parse_field_groups(&meta, &mut state.read_groups, &mut state.write_groups),
            "filter" => {
                let parsed = parse_field_filter(&meta)?;
                state.filters.push((parsed, key.span()));
                Ok(())
            }
            other => Err(meta.error(format!(
                "unknown field attribute `#[api({other})]`; expected one of: \
                 `read`, `write`, `identifier`, `iri`, `required`, `nullable`, \
                 `sortable`, `filter`, `groups`, `max_depth`, `security`, `description`, `example`"
            ))),
        }
    })
}

fn parse_field_groups(
    meta: &syn::meta::ParseNestedMeta<'_>,
    read_groups: &mut Vec<String>,
    write_groups: &mut Vec<String>,
) -> syn::Result<()> {
    meta.parse_nested_meta(|g| {
        let Some(key) = g.path.get_ident() else {
            return Err(g.error("expected `read` or `write` inside `groups(...)`"));
        };
        match key.to_string().as_str() {
            "read" => {
                read_groups.extend(parse_string_array(&g)?);
                Ok(())
            }
            "write" => {
                write_groups.extend(parse_string_array(&g)?);
                Ok(())
            }
            other => Err(g.error(format!(
                "unknown `groups(...)` key `{other}`; expected `read` or `write`"
            ))),
        }
    })
}

fn parse_field_filter(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<ParsedFilterKind> {
    let mut kind: Option<ParsedFilterKind> = None;
    let mut case_insensitive = false;

    meta.parse_nested_meta(|f| {
        let Some(key) = f.path.get_ident() else {
            return Err(f.error("expected a filter type inside `filter(...)`"));
        };
        match key.to_string().as_str() {
            "search" => {
                let strategy = if f.input.peek(Token![=]) {
                    let lit: LitStr = f.value()?.parse()?;
                    parse_search_strategy_str(&lit.value(), lit.span())?
                } else {
                    ParsedSearchStrategy::Partial
                };
                kind = Some(ParsedFilterKind::Search {
                    strategy,
                    case_insensitive,
                });
                Ok(())
            }
            "case_insensitive" => {
                case_insensitive = parse_optional_bool(&f)?;
                if let Some(ParsedFilterKind::Search {
                    case_insensitive: ci,
                    ..
                }) = &mut kind
                {
                    *ci = case_insensitive;
                }
                Ok(())
            }
            "exact" => {
                kind = Some(ParsedFilterKind::Exact);
                Ok(())
            }
            "range" => {
                kind = Some(ParsedFilterKind::Range);
                Ok(())
            }
            "date" => {
                let nulls = if f.input.peek(Token![=]) {
                    let lit: LitStr = f.value()?.parse()?;
                    parse_date_nulls_lit(&lit)?
                } else {
                    ParsedDateNulls::ExcludeNull
                };
                kind = Some(ParsedFilterKind::Date { nulls });
                Ok(())
            }
            "boolean" => {
                kind = Some(ParsedFilterKind::Boolean);
                Ok(())
            }
            "numeric" => {
                kind = Some(ParsedFilterKind::Numeric);
                Ok(())
            }
            "exists" => {
                kind = Some(ParsedFilterKind::Exists);
                Ok(())
            }
            other => Err(f.error(format!(
                "unknown filter `{other}`; expected one of: \
                 `search`, `exact`, `range`, `date`, `boolean`, `numeric`, `exists`"
            ))),
        }
    })?;

    kind.ok_or_else(|| {
        syn::Error::new(
            meta.path.span(),
            "`filter(...)` requires a filter type such as `search = \"partial\"`, `exact`, `range`, `date`, `boolean`, `numeric`, or `exists`",
        )
    })
}

fn parse_search_strategy_str(raw: &str, span: Span) -> syn::Result<ParsedSearchStrategy> {
    match raw {
        "exact" => Ok(ParsedSearchStrategy::Exact),
        "partial" => Ok(ParsedSearchStrategy::Partial),
        "start" => Ok(ParsedSearchStrategy::Start),
        "end" => Ok(ParsedSearchStrategy::End),
        "word_start" => Ok(ParsedSearchStrategy::WordStart),
        other => Err(syn::Error::new(
            span,
            format!(
                "unknown search strategy `{other}`; expected one of: \
                 `exact`, `partial`, `start`, `end`, `word_start`"
            ),
        )),
    }
}

fn parse_date_nulls_lit(lit: &LitStr) -> syn::Result<ParsedDateNulls> {
    match lit.value().as_str() {
        "exclude" | "exclude_null" => Ok(ParsedDateNulls::ExcludeNull),
        "include_before" | "include_null_before" => Ok(ParsedDateNulls::IncludeNullBefore),
        "include_after" | "include_null_after" => Ok(ParsedDateNulls::IncludeNullAfter),
        other => Err(syn::Error::new(
            lit.span(),
            format!(
                "unknown date null handling `{other}`; expected `\"exclude_null\"`, \
                 `\"include_null_before\"`, or `\"include_null_after\"`"
            ),
        )),
    }
}

fn parse_string_array(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<String>> {
    let value = meta.value()?;
    let content;
    bracketed!(content in value);
    let parsed = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
    Ok(parsed.into_iter().map(|lit| lit.value()).collect())
}

pub(crate) fn parse_optional_bool(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<bool> {
    if meta.input.peek(Token![=]) {
        Ok(meta.value()?.parse::<LitBool>()?.value())
    } else {
        Ok(true)
    }
}

/// Extracts and joins Rust `///` doc comments (`#[doc = "..."]`) into a single trimmed string.
pub(crate) fn extract_doc_comment(attrs: &[syn::Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("doc") {
            continue;
        }
        if let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(expr_lit) = &nv.value
            && let syn::Lit::Str(lit_str) = &expr_lit.lit
        {
            let raw = lit_str.value();
            let trimmed = raw.strip_prefix(' ').unwrap_or(&raw).trim_end();
            lines.push(trimmed.to_owned());
        }
    }
    let joined = lines.join("\n").trim().to_owned();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// If `ty` is `Option<T>`, returns `T`.
pub(crate) fn extract_option_inner(ty: &Type) -> Option<Type> {
    extract_single_generic_arg(ty, "Option")
}

pub(crate) fn detect_relation(ty: &Type) -> DetectedRelation {
    if let Some(inner) = extract_single_generic_arg(ty, "Iri") {
        return DetectedRelation::Iri {
            target_name: type_last_ident(&inner),
        };
    }
    if let Some(inner) = extract_single_generic_arg(ty, "Embedded") {
        return DetectedRelation::Embedded {
            target_name: type_last_ident(&inner),
        };
    }
    DetectedRelation::None
}

fn extract_single_generic_arg(ty: &Type, outer_name: &str) -> Option<Type> {
    let Type::Path(type_path) = ty else {
        return None;
    };
    if type_path.qself.is_some() {
        return None;
    }
    let last = type_path.path.segments.last()?;
    if last.ident != outer_name {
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

fn type_last_ident(ty: &Type) -> String {
    if let Type::Path(type_path) = ty
        && let Some(last) = type_path.path.segments.last()
    {
        return last.ident.to_string();
    }
    "Unknown".to_owned()
}

pub fn snake_to_camel(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut upper_next = false;
    for ch in input.chars() {
        if ch == '_' {
            upper_next = true;
        } else if upper_next {
            out.extend(ch.to_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn to_pascal_case(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut upper_next = true;
    for ch in input.chars() {
        if ch == '_' || ch == '.' || ch == '-' || ch == '/' {
            upper_next = true;
        } else if upper_next {
            out.extend(ch.to_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_src(src: &str) -> syn::Result<ParsedResource> {
        let input: DeriveInput = syn::parse_str(src)?;
        parse_resource(&input)
    }

    #[test]
    fn rejects_invalid_struct_shapes_and_unknown_attributes() {
        let cases = [
            "#[api(path = \"/a\")] pub struct Generic<T> { pub id: T }",
            "#[api(path = \"/a\")] pub struct Tuple(pub i32);",
            "#[api(path = \"/a\")] pub union NotStruct { pub a: i32 }",
            r#"#[api(path = "/a", unknown = "x")] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", a::b = "x")] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", name_converter = "kebab")] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", cache(unknown = 1))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", cache(a::b = 1))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", pagination(unknown = 1))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", pagination(a::b = 1))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", order(title = "sideways"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", order(a::b = "asc"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", related_filter(unknown = "x"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", related_filter(a::b = "x"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", related_filter(path = "a.b", kind = "bogus"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", related_filter(path = "a.b", strategy = "bogus"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", related_filter(path = "a.b", kind = "date", nulls = "bogus"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", custom_filter(unknown = "x"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", custom_filter(a::b = "x"))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", operations(unknown(provider = P)))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", operations(a::b(provider = P)))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", operations(get(unknown = "x")))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a", operations(get(a::b = "x")))] pub struct A { pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(unknown = "x")] pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(a::b = "x")] pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(filter())] pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(filter(unknown))] pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(filter(search = "bogus"))] pub id: i32 }"#,
            r#"#[api(path = "/a")] pub struct A { #[api(filter(date = "bogus"))] pub id: i32 }"#,
        ];

        for (idx, src) in cases.iter().enumerate() {
            assert!(
                parse_src(src).is_err(),
                "case {idx} should fail parsing: {src}"
            );
        }
    }
}

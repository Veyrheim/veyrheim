//! Procedural macros for **Veyrheim**.
//!
//! Provides:
//! - `#[derive(ApiResource)]` to parse compile-time `#[api(...)]` attributes, verify operation
//!   provider/processor requirements with precise spanned diagnostics, and generate static
//!   `ResourceMetadata`, typed DTOs, `{Resource}Filterable` / `{Resource}Filters`, subresource
//!   `UriVariables`, `ValidateResource`, `ApiResource`, and `ResolveOperations`.
//! - `#[provider(...)]` and `#[processor(...)]` attribute macros for trait `impl` blocks that
//!   generate the backing struct, `const fn new(...)`, and startup `from_registry` dependency
//!   injection from `App::state(...)`.

mod attr_helpers;
mod codegen;
mod codegen_dtos;
mod codegen_filters;
mod discover_modules;
mod dto_attr;
mod dto_codegen;
mod enum_codegen;
mod handler;
mod parse;
mod resource_attr;
mod security_expr;
mod validate;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Declares a Veyrheim API resource with implied `Debug`, `Clone`, `Default` (or `Copy`,
/// `PartialEq`, `Eq` for unit-variant enums), automatic `garde::Validate` + `allow_unvalidated`
/// wiring when `#[garde(...)]` rules are present, optional `orm` / `orm = "read"` shorthands, and
/// automatic `id` identifier inference.
#[proc_macro_attribute]
pub fn api_resource(args: TokenStream, input: TokenStream) -> TokenStream {
    match resource_attr::expand_api_resource_attr(args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Declares a custom Veyrheim operation DTO with implied `Debug`, `Clone`, `ApiDto`, Serde
/// derives (`input`, `output`, or both by default), and automatic `garde::Validate` +
/// `allow_unvalidated` wiring when `#[garde(...)]` rules are present.
#[proc_macro_attribute]
pub fn api_dto(args: TokenStream, input: TokenStream) -> TokenStream {
    match dto_attr::expand_api_dto_attr(args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Scans `src/` (or a specified subdirectory) at compile time and emits sorted `pub mod <name>;`
/// declarations so newly added resource and service files compile and auto-register without editing
/// `src/lib.rs`.
#[proc_macro]
pub fn discover_modules(input: TokenStream) -> TokenStream {
    match discover_modules::expand_discover_modules(input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `ApiResource`, `ValidateResource`, and `ResolveOperations` for a pure API contract
/// struct.
#[proc_macro_derive(ApiResource, attributes(api))]
pub fn derive_api_resource(input: TokenStream) -> TokenStream {
    let derive_input = parse_macro_input!(input as DeriveInput);
    match expand_api_resource(&derive_input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `ApiDto` for custom operation `input` or `output` DTO structs, generating compile-time
/// OpenAPI 3.1 schema metadata and optional `garde` validation integration.
#[proc_macro_derive(ApiDto, attributes(api))]
pub fn derive_api_dto(input: TokenStream) -> TokenStream {
    let derive_input = parse_macro_input!(input as DeriveInput);
    match dto_codegen::expand_api_dto(&derive_input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates a provider struct, `const fn new(...)`, and `from_registry` startup dependency
/// injection directly from an `ItemProvider` or `CollectionProvider` `impl` block.
#[proc_macro_attribute]
pub fn provider(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Provider, args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates a processor struct, `const fn new(...)`, and `from_registry` startup dependency
/// injection directly from a `Processor` `impl` block.
#[proc_macro_attribute]
pub fn processor(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Processor, args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates an authenticator struct, `const fn new(...)`, `from_registry` state injection, and
/// automatic interface-tagged discovery for an `impl Authenticator` block.
#[proc_macro_attribute]
pub fn authenticator(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(
        handler::HandlerKind::Authenticator,
        args.into(),
        input.into(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates a security voter struct, `const fn new(...)`, `from_registry` state injection, and
/// automatic interface-tagged discovery for an `impl SecurityVoter` block.
#[proc_macro_attribute]
pub fn voter(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Voter, args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates a lifecycle hook struct, `const fn new(...)`, `from_registry` state injection, and
/// automatic interface-tagged discovery (with optional `priority = <i32>`) for an
/// `impl LifecycleHook` block.
#[proc_macro_attribute]
pub fn hook(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Hook, args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn expand_api_resource(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    if let syn::Data::Enum(data_enum) = &input.data {
        return enum_codegen::expand_enum_resource(input, data_enum);
    }
    let parsed = parse::parse_resource(input)?;
    let validated = validate::validate_resource(&parsed)?;
    Ok(codegen::generate_resource(&validated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_full_api_resource_struct_into_valid_rust() {
        let input: DeriveInput = syn::parse_str(
            r#"
            #[api(
                crate = ::veyrheim_core,
                path = "/books",
                types = ["https://schema.org/Book"],
                security = "is_authenticated()",
                cache(max_age = 60, public = true),
                property_filter,
                operations(
                    get(provider = BookProvider, normalization_groups = ["book:read"]),
                    get_collection(provider = BookProvider),
                    post(processor = BookProcessor, input = CreateBookDto, output = BookOutDto),
                    patch(provider = BookProvider, processor = BookProcessor),
                    delete(provider = BookProvider, processor = BookProcessor),
                    subresource(path = "/authors/{author_id}/books", provider = AuthorBooksProvider, uri_variables(author_id: i32)),
                ),
            )]
            pub struct Book {
                #[api(identifier)]
                pub id: i32,
                #[api(sortable, filter(search = "partial"), groups(read = ["book:read"]))]
                pub title: String,
                #[api(filter(range))]
                pub price: i32,
                #[api(filter(boolean))]
                pub active: bool,
                #[api(filter(exists))]
                pub summary: Option<String>,
            }
            "#,
        )
        .unwrap();

        let tokens = expand_api_resource(&input).expect("expand_api_resource must succeed");
        let _file: syn::File = syn::parse2(tokens.clone()).expect("generated code must parse");
        let s = tokens.to_string();
        assert!(s.contains("impl :: veyrheim_core :: ApiResource for Book"));
        assert!(s.contains("impl :: veyrheim_core :: ResolveOperations for Book"));
        assert!(s.contains("impl :: veyrheim_core :: ResourceFilters for BookFilters"));
    }

    #[test]
    fn expands_enum_resource_and_api_dto_into_valid_rust() {
        let enum_input: DeriveInput = syn::parse_str(
            r#"
            #[api(crate = ::veyrheim_core, path = "/statuses")]
            pub enum OrderStatus {
                Pending,
                Shipped,
            }
            "#,
        )
        .unwrap();
        let enum_tokens = expand_api_resource(&enum_input).expect("enum resource must expand");
        let _file: syn::File = syn::parse2(enum_tokens.clone()).expect("valid rust");
        assert!(enum_tokens.to_string().contains("EnumVariantResource"));

        let dto_input: DeriveInput = syn::parse_str(
            r#"
            #[serde(rename_all = "camelCase")]
            #[api(crate = ::veyrheim_core, description = "Create book payload")]
            pub struct CreateBookDto {
                #[api(description = "Book title", example = "Dune")]
                pub book_title: String,
                pub subtitle: Option<String>,
            }
            "#,
        )
        .unwrap();
        let dto_tokens = dto_codegen::expand_api_dto(&dto_input).expect("api dto must expand");
        let _file: syn::File = syn::parse2(dto_tokens.clone()).expect("valid rust");
        assert!(dto_tokens.to_string().contains("ApiDto"));
        assert!(dto_tokens.to_string().contains("bookTitle"));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn expands_all_filters_groups_security_cache_and_field_types() {
        let input: DeriveInput = syn::parse_str(
            r#"
            /// Rich book resource.
            #[api(
                crate = "::veyrheim_core",
                short_name = "BookResource",
                path = "/books",
                tag = "Catalog",
                types = ["https://schema.org/Book"],
                name_converter = "camelCase",
                property_filter = true,
                max_depth = 3,
                validate = true,
                provider = DefaultBookProvider,
                processor = DefaultBookProcessor,
                security = "is_authenticated()",
                security_message = "Auth required",
                cache(
                    max_age = 60,
                    shared_max_age = 120,
                    stale_while_revalidate = 30,
                    stale_if_error = 600,
                    public = true,
                    vary = ["Accept", "Authorization"],
                    etag = true
                ),
                pagination(
                    items_per_page = 25,
                    max_items_per_page = 100,
                    client_items_per_page = true,
                    partial = true,
                    client_partial = true,
                    cursor = true
                ),
                order(book_title = "asc", published_at = "desc"),
                related_filter(path = "author.name", kind = "search", strategy = "start", case_insensitive = true),
                related_filter(path = "author.born_at", kind = "date", nulls = "include_null_before"),
                related_filter(path = "author.age", kind = "numeric"),
                related_filter(path = "author.active", kind = "boolean"),
                related_filter(path = "author.bio", kind = "exists"),
                related_filter(path = "author.score", kind = "range"),
                related_filter(path = "author.code", kind = "exact"),
                custom_filter(name = "full_text", filter = FullTextFilter),
                operations(
                    get(
                        summary = "Fetch book",
                        description = "Returns a single book",
                        tag = "Books",
                        deprecated = "Use v2",
                        sunset = "2027-01-01",
                        normalization_groups = ["book:read", "book:detail"],
                        security = "is_granted('ROLE_USER')",
                        security_fn = check_get,
                        cache(max_age = 10)
                    ),
                    get_collection(deprecated),
                    post(
                        status = 202,
                        denormalization_groups = ["book:write"],
                        validation_groups = ["Create"],
                        security_post_denormalize = "is_authenticated()",
                        security_post_denormalize_fn = check_post,
                        security_message = "Denied",
                        messenger = true
                    ),
                    put(provider = BookProvider, processor = BookProcessor),
                    patch(provider = BookProvider, processor = BookProcessor, input = PatchBookDto, output = BookOutDto),
                    delete(provider = BookProvider, processor = BookProcessor),
                    custom(path = "/books/{id}/publish", method = "POST", name = "publish_book", provider = BookProvider, processor = PublishProc, status = 202),
                    subresource(path = "/authors/{author_id}/books", provider = AuthorBooksProvider, uri_variables(author_id: i32)),
                ),
            )]
            pub struct Book {
                #[api(identifier)]
                pub id: Uuid,
                #[garde(length(min = 1))]
                #[api(
                    read,
                    write,
                    required = true,
                    nullable = false,
                    sortable,
                    max_depth = 2,
                    iri = "https://schema.org/name",
                    description = "Book title",
                    example = "Dune",
                    security = "is_authenticated()",
                    groups(read = ["book:read"], write = ["book:write"]),
                    filter(search = "exact"),
                    filter(search = "start"),
                    filter(search = "end"),
                    filter(search = "word_start"),
                    filter(search = "partial")
                )]
                pub book_title: String,
                #[api(read, sortable, filter(date = "exclude_null"))]
                pub published_at: DateTime<Utc>,
                #[api(write)]
                pub internal_secret: String,
                #[api(filter(date = "include_null_after"))]
                pub release_date: NaiveDate,
                #[api(filter(date = "include_null_before"))]
                pub archived_at: Option<DateTime<Utc>>,
                #[api(filter(numeric))]
                pub price: Decimal,
                #[api(filter(exact))]
                pub rating: f64,
                pub pages: u64,
                pub author: Iri<Author>,
                pub publisher: Option<Embedded<Publisher>>,
                pub tags: Vec<String>,
                pub extra: serde_json::Value,
            }
            "#,
        )
        .unwrap();

        let tokens = expand_api_resource(&input).expect("rich resource should expand");
        let _file: syn::File = syn::parse2(tokens.clone()).expect("generated code must parse");
        let s = tokens.to_string();
        assert!(s.contains("BookResource"));
        assert!(s.contains("bookTitle"));
        assert!(s.contains("FullTextFilter"));
        assert!(s.contains("publish_book"));
        assert!(s.contains("ValidationContext"));
    }

    #[test]
    fn expands_default_facade_snake_case_and_garde_context() {
        let input: DeriveInput = syn::parse_str(
            r#"
            #[garde(context(ValidationContext))]
            #[api(
                path = "/items",
                name_converter = "snake_case",
                operations(get(provider = ItemProvider))
            )]
            pub struct Item {
                #[api(identifier)]
                pub id: i32,
                #[garde(length(min = 1))]
                pub item_name: String,
            }
            "#,
        )
        .unwrap();

        let tokens = expand_api_resource(&input).expect("default facade resource should expand");
        let _file: syn::File = syn::parse2(tokens.clone()).expect("generated code must parse");
        let s = tokens.to_string();
        assert!(s.contains("__register_discovered_resource"));
        assert!(s.contains("item_name"));
    }
}

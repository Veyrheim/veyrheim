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

mod codegen;
mod codegen_dtos;
mod codegen_filters;
mod dto_codegen;
mod enum_codegen;
mod handler;
mod parse;
mod security_expr;
mod validate;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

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
///
/// # Examples
///
/// ```rust,ignore
/// #[veyrheim::provider(db: DatabaseConnection)]
/// impl ItemProvider<Book> for BookItemProvider {
///     async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
///         // `&self.db` is injected automatically from `App::state(db)` at startup.
///         ...
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn provider(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Provider, args.into(), input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Generates a processor struct, `const fn new(...)`, and `from_registry` startup dependency
/// injection directly from a `Processor` `impl` block.
///
/// # Examples
///
/// ```rust,ignore
/// #[veyrheim::processor(db: DatabaseConnection)]
/// impl Processor<Book> for CreateBookProcessor {
///     async fn process(&self, book: Book, ctx: &ProcessContext<Book>) -> Result<Option<Book>, ApiError> {
///         // `&self.db` is injected automatically from `App::state(db)` at startup.
///         ...
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn processor(args: TokenStream, input: TokenStream) -> TokenStream {
    match handler::expand_handler(handler::HandlerKind::Processor, args.into(), input.into()) {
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

//! Procedural macros for **Veyrheim**.
//!
//! Provides `#[derive(ApiResource)]` to parse compile-time `#[api(...)]` attributes, verify
//! operation provider/processor requirements with precise spanned diagnostics, and generate:
//!
//! - Static `ResourceMetadata` descriptors.
//! - Typed `{Resource}Read`, `{Resource}Write`, and `{Resource}Patch` DTOs.
//! - Compile-time static assertions checking every declared provider/processor trait impl.
//! - `ApiResource` and `ResolveOperations` trait implementations.

mod codegen;
mod parse;
mod validate;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Derives `ApiResource` and `ResolveOperations` for a pure API contract struct.
///
/// # Attributes
///
/// Struct-level `#[api(...)]`:
/// - `short_name = "Book"` (defaults to the struct identifier)
/// - `path = "/books"` (required, must start with `/`)
/// - `types = ["https://schema.org/Book"]`
/// - `description = "..."`
/// - `pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true)`
/// - `operations(get(provider = ...), get_collection(provider = ...), post(processor = ...), patch(provider = ..., processor = ...), delete(provider = ..., processor = ...))`
/// - `crate = ::veyrheim_core` (optional override; defaults to `::veyrheim::core`)
///
/// Field-level `#[api(...)]`:
/// - `read`, `write`, `identifier`, `iri = "..."`, `required`, `nullable`
#[proc_macro_derive(ApiResource, attributes(api))]
pub fn derive_api_resource(input: TokenStream) -> TokenStream {
    let derive_input = parse_macro_input!(input as DeriveInput);
    match expand_api_resource(&derive_input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn expand_api_resource(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let parsed = parse::parse_resource(input)?;
    let validated = validate::validate_resource(&parsed)?;
    Ok(codegen::generate_resource(&validated))
}

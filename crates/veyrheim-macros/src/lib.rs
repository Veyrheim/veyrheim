//! Procedural macros for **Veyrheim**.
//!
//! Provides `#[derive(ApiResource)]` to parse compile-time `#[api(...)]` attributes, verify
//! operation provider/processor requirements with precise spanned diagnostics, and generate:
//!
//! - Static `ResourceMetadata` descriptors (properties, operations, filters, relations, groups).
//! - Typed `{Resource}Read`, `{Resource}Write`, and `{Resource}Patch` DTOs (plus per-operation
//!   group DTOs and name-converter renames).
//! - Typed `{Resource}Filterable` enum and `{Resource}Filters` struct.
//! - Subresource `UriVariables` structs.
//! - `ValidateResource` (`garde` integration), `ApiResource`, and `ResolveOperations` impls.

mod codegen;
mod codegen_dtos;
mod codegen_filters;
mod parse;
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

fn expand_api_resource(input: &DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let parsed = parse::parse_resource(input)?;
    let validated = validate::validate_resource(&parsed)?;
    Ok(codegen::generate_resource(&validated))
}

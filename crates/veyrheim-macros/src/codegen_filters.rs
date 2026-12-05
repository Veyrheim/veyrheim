//! Code generation for `{Resource}Filterable`, `{Resource}Filters`, and `FilterMetadata`.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Path, Type};

use crate::parse::{
    ParsedDateNulls, ParsedField, ParsedFilterKind, ParsedResource, ParsedSearchStrategy,
    ParsedSortDir, to_pascal_case,
};

pub struct GeneratedFilters {
    pub filterable_ty: TokenStream,
    pub filters_ty: TokenStream,
    pub tokens: TokenStream,
    pub filter_metadata_entries: Vec<TokenStream>,
}

struct FilterFieldSpec {
    struct_field_ident: syn::Ident,
    variant_ident: syn::Ident,
    query_key: String,
    kind: ParsedFilterKind,
    value_ty: Type,
}

pub fn generate_filters(parsed: &ParsedResource) -> GeneratedFilters {
    let core = &parsed.core_crate;
    let collected = collect_filter_specs(parsed);

    let has_any = !collected.variant_idents.is_empty() || !parsed.custom_filters.is_empty();
    if !has_any {
        return GeneratedFilters {
            filterable_ty: quote!(#core::NoFilterable),
            filters_ty: quote!(#core::NoFilters),
            tokens: quote!(),
            filter_metadata_entries: collected.metadata_entries,
        };
    }

    emit_filter_types(parsed, &collected)
}

struct CollectedFilters {
    variant_idents: Vec<syn::Ident>,
    specs: Vec<FilterFieldSpec>,
    sortable_lookups: Vec<(String, syn::Ident)>,
    metadata_entries: Vec<TokenStream>,
}

fn collect_filter_specs(parsed: &ParsedResource) -> CollectedFilters {
    let core = &parsed.core_crate;
    let converter = parsed.name_converter;
    let mut variant_idents = Vec::new();
    let mut seen_variants = HashSet::new();
    let mut specs = Vec::new();
    let mut sortable_lookups = Vec::new();
    let mut metadata_entries = Vec::new();

    for field in &parsed.fields {
        if !field.sortable && field.filters.is_empty() {
            continue;
        }
        let field_str = field.ident.to_string();
        let serialized = converter.convert(&field_str);
        let variant_name = to_pascal_case(&field_str);
        let variant_ident = format_ident!("{variant_name}");
        if seen_variants.insert(variant_name) {
            variant_idents.push(variant_ident.clone());
        }

        if field.sortable {
            sortable_lookups.push((serialized.clone(), variant_ident.clone()));
            metadata_entries.push(make_order_metadata(&serialized, core));
        }

        let inner_ty = field.option_inner.as_ref().unwrap_or(&field.ty);
        for (idx, (kind, _)) in field.filters.iter().enumerate() {
            let struct_field_ident = if idx == 0 {
                field.ident.clone()
            } else {
                format_ident!("{}_{}", field.ident, filter_suffix(*kind))
            };
            metadata_entries.extend(make_filter_metadata(&serialized, *kind, core));
            specs.push(FilterFieldSpec {
                struct_field_ident,
                variant_ident: variant_ident.clone(),
                query_key: serialized.clone(),
                kind: *kind,
                value_ty: inner_ty.clone(),
            });
        }
    }

    for rel in &parsed.related_filters {
        let variant_name = to_pascal_case(&rel.path);
        let variant_ident = format_ident!("{variant_name}");
        if seen_variants.insert(variant_name) {
            variant_idents.push(variant_ident.clone());
        }
        let field_ident = format_ident!("{}", rel.path.replace(['.', '-'], "_"));
        metadata_entries.extend(make_filter_metadata(&rel.path, rel.kind, core));
        specs.push(FilterFieldSpec {
            struct_field_ident: field_ident,
            variant_ident,
            query_key: rel.path.clone(),
            kind: rel.kind,
            value_ty: syn::parse_quote!(::std::string::String),
        });
    }

    if parsed.property_filter_enabled {
        metadata_entries.push(quote! {
            #core::FilterMetadata {
                variable: "properties[]",
                property: "properties",
                kind: #core::FilterKind::Property,
                required: false,
            }
        });
    }

    CollectedFilters {
        variant_idents,
        specs,
        sortable_lookups,
        metadata_entries,
    }
}

fn emit_filter_types(parsed: &ParsedResource, collected: &CollectedFilters) -> GeneratedFilters {
    let core = &parsed.core_crate;
    let vis = &parsed.vis;
    let struct_ident = &parsed.struct_ident;
    let filterable_ident = format_ident!("{struct_ident}Filterable");
    let filters_ident = format_ident!("{struct_ident}Filters");

    let enum_doc = format!(
        "Compile-time enum of every filterable and sortable property on [`{struct_ident}`]."
    );
    let enum_variants: Vec<TokenStream> = collected
        .variant_idents
        .iter()
        .map(|v| {
            let vdoc = format!("Filterable/sortable property `{v}`.");
            quote! {
                #[doc = #vdoc]
                #v
            }
        })
        .collect();

    let filters_doc = format!("Parsed, strongly typed query filters for [`{struct_ident}`].");
    let struct_fields = build_filter_struct_fields(&collected.specs, parsed, core);
    let parse_fields = build_filter_parse_inits(&collected.specs, parsed, core);
    let entry_pushes = build_filter_entry_pushes(&collected.specs, &filterable_ident, core);

    let default_order_entries: Vec<TokenStream> = parsed
        .default_order
        .iter()
        .map(|(field_name, dir, _)| {
            let v = format_ident!("{}", to_pascal_case(field_name));
            let dir_tok = match dir {
                ParsedSortDir::Asc => quote!(#core::SortDirection::Asc),
                ParsedSortDir::Desc => quote!(#core::SortDirection::Desc),
            };
            quote!((#filterable_ident::#v, #dir_tok))
        })
        .collect();

    let order_lookup_arms: Vec<TokenStream> = collected
        .sortable_lookups
        .iter()
        .map(|(key, variant)| {
            quote!(#key => ::core::option::Option::Some(#filterable_ident::#variant))
        })
        .collect();

    let tokens = quote! {
        #[doc = #enum_doc]
        #[derive(
            ::core::fmt::Debug,
            ::core::clone::Clone,
            ::core::marker::Copy,
            ::core::cmp::PartialEq,
            ::core::cmp::Eq,
            ::core::hash::Hash,
        )]
        #vis enum #filterable_ident {
            #(#enum_variants,)*
        }

        #[doc = #filters_doc]
        #[derive(::core::fmt::Debug, ::core::default::Default, ::core::clone::Clone)]
        #vis struct #filters_ident {
            #(#struct_fields,)*
        }

        impl #core::ResourceFilters for #filters_ident {
            type Filterable = #filterable_ident;

            fn parse_query(
                query: &#core::QueryParams,
            ) -> ::core::result::Result<Self, #core::ApiError> {
                let _ = query;
                ::core::result::Result::Ok(Self {
                    #(#parse_fields,)*
                })
            }

            fn parse_order(
                query: &#core::QueryParams,
            ) -> ::core::result::Result<#core::OrderSpec<Self::Filterable>, #core::ApiError> {
                #core::parse_order_query(
                    query,
                    &[#(#default_order_entries),*],
                    |name| match name {
                        #(#order_lookup_arms,)*
                        _ => ::core::option::Option::None,
                    },
                )
            }

            fn entries(
                &self,
            ) -> ::std::vec::Vec<(Self::Filterable, #core::FilterCondition)> {
                let mut out = ::std::vec::Vec::new();
                #(#entry_pushes)*
                out
            }
        }
    };

    GeneratedFilters {
        filterable_ty: quote!(#filterable_ident),
        filters_ty: quote!(#filters_ident),
        tokens,
        filter_metadata_entries: collected.metadata_entries.clone(),
    }
}

fn build_filter_struct_fields(
    specs: &[FilterFieldSpec],
    parsed: &ParsedResource,
    core: &Path,
) -> Vec<TokenStream> {
    let mut fields: Vec<TokenStream> = specs
        .iter()
        .map(|spec| {
            let ident = &spec.struct_field_ident;
            let val_ty = &spec.value_ty;
            let fdoc = format!("Filter on `{}`.", spec.query_key);
            let field_ty = match spec.kind {
                ParsedFilterKind::Search { .. } => quote!(#core::SearchFilter),
                ParsedFilterKind::Exact => quote!(#core::ExactFilter<#val_ty>),
                ParsedFilterKind::Range => quote!(#core::RangeFilter<#val_ty>),
                ParsedFilterKind::Date { .. } => quote!(#core::DateFilter),
                ParsedFilterKind::Boolean => quote!(#core::BooleanFilter),
                ParsedFilterKind::Numeric => quote!(#core::NumericFilter<#val_ty>),
                ParsedFilterKind::Exists => quote!(#core::ExistsFilter),
            };
            quote! {
                #[doc = #fdoc]
                pub #ident: ::core::option::Option<#field_ty>
            }
        })
        .collect();

    for cf in &parsed.custom_filters {
        let ident = &cf.name;
        let ty = &cf.filter_ty;
        let fdoc = format!("Custom filter `{ident}`.");
        fields.push(quote! {
            #[doc = #fdoc]
            pub #ident: ::core::option::Option<<#ty as #core::CustomFilter>::Value>
        });
    }

    fields
}

fn build_filter_parse_inits(
    specs: &[FilterFieldSpec],
    parsed: &ParsedResource,
    core: &Path,
) -> Vec<TokenStream> {
    let mut inits: Vec<TokenStream> = specs
        .iter()
        .map(|spec| {
            let ident = &spec.struct_field_ident;
            let key = &spec.query_key;
            let val_ty = &spec.value_ty;
            let expr = match spec.kind {
                ParsedFilterKind::Search {
                    strategy,
                    case_insensitive,
                } => {
                    let strat_tok = search_strategy_tokens(strategy, core);
                    quote!(#core::SearchFilter::parse(query, #key, #strat_tok, #case_insensitive))
                }
                ParsedFilterKind::Exact => {
                    quote!(#core::ExactFilter::<#val_ty>::parse(query, #key)?)
                }
                ParsedFilterKind::Range => {
                    quote!(#core::RangeFilter::<#val_ty>::parse(query, #key)?)
                }
                ParsedFilterKind::Date { nulls } => {
                    let nulls_tok = date_nulls_tokens(nulls, core);
                    quote!(#core::DateFilter::parse(query, #key, #nulls_tok)?)
                }
                ParsedFilterKind::Boolean => quote!(#core::BooleanFilter::parse(query, #key)?),
                ParsedFilterKind::Numeric => {
                    quote!(#core::NumericFilter::<#val_ty>::parse(query, #key)?)
                }
                ParsedFilterKind::Exists => quote!(#core::ExistsFilter::parse(query, #key)?),
            };
            quote!(#ident: #expr)
        })
        .collect();

    for cf in &parsed.custom_filters {
        let ident = &cf.name;
        let ty = &cf.filter_ty;
        inits.push(quote!(#ident: <#ty as #core::CustomFilter>::parse(query)?));
    }

    inits
}

fn build_filter_entry_pushes(
    specs: &[FilterFieldSpec],
    filterable_ident: &syn::Ident,
    core: &Path,
) -> Vec<TokenStream> {
    specs
        .iter()
        .map(|spec| {
            let ident = &spec.struct_field_ident;
            let variant = &spec.variant_ident;
            match spec.kind {
                ParsedFilterKind::Search { .. } => quote! {
                    if let ::core::option::Option::Some(ref v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Search(v.clone()),
                        ));
                    }
                },
                ParsedFilterKind::Exact => quote! {
                    if let ::core::option::Option::Some(ref v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::ExactScalars(v.to_scalars()),
                        ));
                    }
                },
                ParsedFilterKind::Range => quote! {
                    if let ::core::option::Option::Some(ref v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Range(v.to_scalars()),
                        ));
                    }
                },
                ParsedFilterKind::Date { .. } => quote! {
                    if let ::core::option::Option::Some(ref v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Date(v.clone()),
                        ));
                    }
                },
                ParsedFilterKind::Boolean => quote! {
                    if let ::core::option::Option::Some(v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Boolean(v.0),
                        ));
                    }
                },
                ParsedFilterKind::Numeric => quote! {
                    if let ::core::option::Option::Some(ref v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Numeric(v.to_scalars()),
                        ));
                    }
                },
                ParsedFilterKind::Exists => quote! {
                    if let ::core::option::Option::Some(v) = self.#ident {
                        out.push((
                            #filterable_ident::#variant,
                            #core::FilterCondition::Exists(v.0),
                        ));
                    }
                },
            }
        })
        .collect()
}

fn make_order_metadata(serialized: &str, core: &Path) -> TokenStream {
    let var = format!("order[{serialized}]");
    quote! {
        #core::FilterMetadata {
            variable: #var,
            property: #serialized,
            kind: #core::FilterKind::Order,
            required: false,
        }
    }
}

fn make_filter_metadata(property: &str, kind: ParsedFilterKind, core: &Path) -> Vec<TokenStream> {
    match kind {
        ParsedFilterKind::Search {
            strategy,
            case_insensitive,
        } => {
            let strat = search_strategy_tokens(strategy, core);
            vec![quote! {
                #core::FilterMetadata {
                    variable: #property,
                    property: #property,
                    kind: #core::FilterKind::Search {
                        strategy: #strat,
                        case_insensitive: #case_insensitive,
                    },
                    required: false,
                }
            }]
        }
        ParsedFilterKind::Exact => vec![quote! {
            #core::FilterMetadata {
                variable: #property,
                property: #property,
                kind: #core::FilterKind::Exact,
                required: false,
            }
        }],
        ParsedFilterKind::Range => ["gt", "gte", "lt", "lte", "between"]
            .into_iter()
            .map(|op| {
                let var = format!("{property}[{op}]");
                quote! {
                    #core::FilterMetadata {
                        variable: #var,
                        property: #property,
                        kind: #core::FilterKind::Range,
                        required: false,
                    }
                }
            })
            .collect(),
        ParsedFilterKind::Date { nulls } => {
            let nulls_tok = date_nulls_tokens(nulls, core);
            ["before", "strictly_before", "after", "strictly_after"]
                .into_iter()
                .map(|op| {
                    let var = format!("{property}[{op}]");
                    quote! {
                        #core::FilterMetadata {
                            variable: #var,
                            property: #property,
                            kind: #core::FilterKind::Date { null_management: #nulls_tok },
                            required: false,
                        }
                    }
                })
                .collect()
        }
        ParsedFilterKind::Boolean => vec![quote! {
            #core::FilterMetadata {
                variable: #property,
                property: #property,
                kind: #core::FilterKind::Boolean,
                required: false,
            }
        }],
        ParsedFilterKind::Numeric => vec![quote! {
            #core::FilterMetadata {
                variable: #property,
                property: #property,
                kind: #core::FilterKind::Numeric,
                required: false,
            }
        }],
        ParsedFilterKind::Exists => {
            let var = format!("exists[{property}]");
            vec![quote! {
                #core::FilterMetadata {
                    variable: #var,
                    property: #property,
                    kind: #core::FilterKind::Exists,
                    required: false,
                }
            }]
        }
    }
}

fn search_strategy_tokens(strategy: ParsedSearchStrategy, core: &Path) -> TokenStream {
    match strategy {
        ParsedSearchStrategy::Exact => quote!(#core::SearchStrategy::Exact),
        ParsedSearchStrategy::Partial => quote!(#core::SearchStrategy::Partial),
        ParsedSearchStrategy::Start => quote!(#core::SearchStrategy::Start),
        ParsedSearchStrategy::End => quote!(#core::SearchStrategy::End),
        ParsedSearchStrategy::WordStart => quote!(#core::SearchStrategy::WordStart),
    }
}

fn date_nulls_tokens(nulls: ParsedDateNulls, core: &Path) -> TokenStream {
    match nulls {
        ParsedDateNulls::ExcludeNull => quote!(#core::DateNullManagement::ExcludeNull),
        ParsedDateNulls::IncludeNullBefore => quote!(#core::DateNullManagement::IncludeNullBefore),
        ParsedDateNulls::IncludeNullAfter => quote!(#core::DateNullManagement::IncludeNullAfter),
    }
}

const fn filter_suffix(kind: ParsedFilterKind) -> &'static str {
    match kind {
        ParsedFilterKind::Search { .. } => "search",
        ParsedFilterKind::Exact => "exact",
        ParsedFilterKind::Range => "range",
        ParsedFilterKind::Date { .. } => "date",
        ParsedFilterKind::Boolean => "boolean",
        ParsedFilterKind::Numeric => "numeric",
        ParsedFilterKind::Exists => "exists",
    }
}

#[allow(dead_code)]
fn _field_unused_guard(_: &ParsedField) {}

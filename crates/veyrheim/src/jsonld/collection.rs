//! Hydra `hydra:Collection` serialization with query-preserving `hydra:view` and `hydra:search`.

use crate::core::{ApiError, ApiResource, Page, PageMode, QueryParams};
use serde_json::{Map, Value};

use crate::jsonld::context::{ContextMode, build_resource_context_with_prefix, join_prefix};
use crate::jsonld::item::{SerializeOptions, serialize_member_item_with_options};
use crate::jsonld::search::build_hydra_search;

/// Serializes a [`Page`] of [`ApiResource`] items into a JSON-LD `hydra:Collection` document.
///
/// # Errors
///
/// Returns `500 Internal Server Error` if any member fails to serialize.
pub fn serialize_collection<R: ApiResource>(
    page: &Page<R>,
    collection_iri: &str,
    context_mode: ContextMode,
) -> Result<Value, ApiError> {
    serialize_collection_with_options(
        page,
        collection_iri,
        &QueryParams::default(),
        &SerializeOptions {
            context_mode,
            ..SerializeOptions::default()
        },
    )
}

/// Serializes a [`Page`] into a `hydra:Collection` preserving active query parameters in
/// `hydra:view` and emitting `hydra:search` (`hydra:IriTemplate`) when filters are declared.
///
/// # Errors
///
/// Returns `500 Internal Server Error` if any member fails to serialize.
pub fn serialize_collection_with_options<R: ApiResource>(
    page: &Page<R>,
    collection_iri: &str,
    query: &QueryParams,
    options: &SerializeOptions<'_>,
) -> Result<Value, ApiError> {
    let mut members = Vec::with_capacity(page.items.len());
    for item in &page.items {
        members.push(serialize_member_item_with_options(item, options)?);
    }

    let docs_path = options.docs_jsonld_path.map_or_else(
        || join_prefix(options.api_prefix, "/docs.jsonld"),
        str::to_owned,
    );
    let mut obj = Map::new();
    obj.insert(
        "@context".to_owned(),
        build_resource_context_with_prefix(
            R::METADATA,
            options.context_mode,
            options.api_prefix,
            &docs_path,
        ),
    );
    obj.insert("@id".to_owned(), Value::String(collection_iri.to_owned()));
    obj.insert(
        "@type".to_owned(),
        Value::String("hydra:Collection".to_owned()),
    );

    if let Some(total) = page.total_items() {
        obj.insert("hydra:totalItems".to_owned(), Value::from(total));
    }

    obj.insert("hydra:member".to_owned(), Value::Array(members));

    if let Some(view) = build_hydra_view(page, collection_iri, query) {
        obj.insert("hydra:view".to_owned(), Value::Object(view));
    }

    if let Some(search) = build_hydra_search(R::METADATA, collection_iri) {
        obj.insert("hydra:search".to_owned(), search);
    }

    Ok(Value::Object(obj))
}

fn build_hydra_view<R>(
    page: &Page<R>,
    collection_iri: &str,
    query: &QueryParams,
) -> Option<Map<String, Value>> {
    match &page.mode {
        PageMode::Numbered {
            page: current_page,
            items_per_page,
            total_items,
        } => build_numbered_view(
            collection_iri,
            query,
            *current_page,
            *items_per_page,
            *total_items,
        ),
        PageMode::Partial {
            page: current_page,
            has_next,
            ..
        } => build_partial_view(collection_iri, query, *current_page, *has_next),
        PageMode::Cursor {
            next_cursor,
            prev_cursor,
            ..
        } => build_cursor_view(
            collection_iri,
            query,
            prev_cursor.as_deref(),
            next_cursor.as_deref(),
        ),
    }
}

fn build_numbered_view(
    collection_iri: &str,
    query: &QueryParams,
    current_page: u64,
    items_per_page: u64,
    total_items: u64,
) -> Option<Map<String, Value>> {
    let last_page = if items_per_page == 0 || total_items == 0 {
        1
    } else {
        total_items.div_ceil(items_per_page)
    };

    if last_page <= 1 && current_page <= 1 {
        return None;
    }

    let mut view = new_view_map(page_iri(collection_iri, query, current_page));
    view.insert(
        "hydra:first".to_owned(),
        Value::String(page_iri(collection_iri, query, 1)),
    );
    view.insert(
        "hydra:last".to_owned(),
        Value::String(page_iri(collection_iri, query, last_page)),
    );
    if current_page > 1 {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(page_iri(collection_iri, query, current_page - 1)),
        );
    }
    if current_page < last_page {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(page_iri(collection_iri, query, current_page + 1)),
        );
    }
    Some(view)
}

fn build_partial_view(
    collection_iri: &str,
    query: &QueryParams,
    current_page: u64,
    has_next: bool,
) -> Option<Map<String, Value>> {
    if !has_next && current_page <= 1 {
        return None;
    }
    let mut view = new_view_map(page_iri(collection_iri, query, current_page));
    if current_page > 1 {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(page_iri(collection_iri, query, current_page - 1)),
        );
    }
    if has_next {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(page_iri(collection_iri, query, current_page + 1)),
        );
    }
    Some(view)
}

fn build_cursor_view(
    collection_iri: &str,
    query: &QueryParams,
    prev_cursor: Option<&str>,
    next_cursor: Option<&str>,
) -> Option<Map<String, Value>> {
    if prev_cursor.is_none() && next_cursor.is_none() {
        return None;
    }
    let current_cursor = query.get_one("cursor").ok().flatten();
    let current_id = match current_cursor {
        Some(c) => cursor_iri(collection_iri, query, c),
        None => build_url_with_params(collection_iri, &preserved_params(query, "cursor")),
    };
    let mut view = new_view_map(current_id);
    if let Some(prev) = prev_cursor {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(cursor_iri(collection_iri, query, prev)),
        );
    }
    if let Some(next) = next_cursor {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(cursor_iri(collection_iri, query, next)),
        );
    }
    Some(view)
}

fn new_view_map(id: String) -> Map<String, Value> {
    let mut view = Map::new();
    view.insert("@id".to_owned(), Value::String(id));
    view.insert(
        "@type".to_owned(),
        Value::String("hydra:PartialCollectionView".to_owned()),
    );
    view
}

fn preserved_params(query: &QueryParams, exclude_key: &str) -> Vec<(String, String)> {
    query
        .raw_pairs()
        .iter()
        .filter(|(k, _)| k != exclude_key)
        .cloned()
        .collect()
}

fn page_iri(base: &str, query: &QueryParams, page: u64) -> String {
    let mut params = preserved_params(query, "page");
    params.push(("page".to_owned(), page.to_string()));
    build_url_with_params(base, &params)
}

fn cursor_iri(base: &str, query: &QueryParams, cursor: &str) -> String {
    let mut params = preserved_params(query, "cursor");
    params.push(("cursor".to_owned(), cursor.to_owned()));
    build_url_with_params(base, &params)
}

fn build_url_with_params(base: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return base.to_owned();
    }
    let joined: String = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    if base.contains('?') {
        format!("{base}&{joined}")
    } else {
        format!("{base}?{joined}")
    }
}

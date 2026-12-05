//! Hydra `hydra:Collection` serialization with page-based pagination metadata.

use serde_json::{Map, Value};
use veyrheim_core::{ApiError, ApiResource, Page, PageMode};

use crate::context::{ContextMode, build_resource_context};
use crate::item::serialize_member_item;

/// Serializes a [`Page`] of [`ApiResource`] items into a JSON-LD `hydra:Collection` document.
///
/// Includes `@context`, `@id`, `@type: "hydra:Collection"`, `hydra:member`, `hydra:totalItems`
/// (when available), and `hydra:view` (`hydra:PartialCollectionView`) for multi-page numbered
/// collections.
///
/// # Errors
///
/// Returns `500 Internal Server Error` if any member fails to serialize.
pub fn serialize_collection<R: ApiResource>(
    page: &Page<R>,
    collection_iri: &str,
    context_mode: ContextMode,
) -> Result<Value, ApiError> {
    let mut members = Vec::with_capacity(page.items.len());
    for item in &page.items {
        members.push(serialize_member_item(item)?);
    }

    let mut obj = Map::new();
    obj.insert(
        "@context".to_owned(),
        build_resource_context(R::METADATA, context_mode),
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

    if let Some(view) = build_hydra_view(page, collection_iri) {
        obj.insert("hydra:view".to_owned(), Value::Object(view));
    }

    Ok(Value::Object(obj))
}

fn build_hydra_view<R>(page: &Page<R>, collection_iri: &str) -> Option<Map<String, Value>> {
    match &page.mode {
        PageMode::Numbered {
            page: current_page,
            items_per_page,
            total_items,
        } => build_numbered_view(collection_iri, *current_page, *items_per_page, *total_items),
        PageMode::Partial {
            page: current_page,
            has_next,
            ..
        } => build_partial_view(collection_iri, *current_page, *has_next),
        PageMode::Cursor {
            next_cursor,
            prev_cursor,
            ..
        } => build_cursor_view(
            collection_iri,
            prev_cursor.as_deref(),
            next_cursor.as_deref(),
        ),
    }
}

fn build_numbered_view(
    collection_iri: &str,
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

    let mut view = new_view_map(page_iri(collection_iri, current_page));
    view.insert(
        "hydra:first".to_owned(),
        Value::String(page_iri(collection_iri, 1)),
    );
    view.insert(
        "hydra:last".to_owned(),
        Value::String(page_iri(collection_iri, last_page)),
    );
    if current_page > 1 {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(page_iri(collection_iri, current_page - 1)),
        );
    }
    if current_page < last_page {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(page_iri(collection_iri, current_page + 1)),
        );
    }
    Some(view)
}

fn build_partial_view(
    collection_iri: &str,
    current_page: u64,
    has_next: bool,
) -> Option<Map<String, Value>> {
    if !has_next && current_page <= 1 {
        return None;
    }
    let mut view = new_view_map(page_iri(collection_iri, current_page));
    if current_page > 1 {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(page_iri(collection_iri, current_page - 1)),
        );
    }
    if has_next {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(page_iri(collection_iri, current_page + 1)),
        );
    }
    Some(view)
}

fn build_cursor_view(
    collection_iri: &str,
    prev_cursor: Option<&str>,
    next_cursor: Option<&str>,
) -> Option<Map<String, Value>> {
    if prev_cursor.is_none() && next_cursor.is_none() {
        return None;
    }
    let mut view = new_view_map(collection_iri.to_owned());
    if let Some(prev) = prev_cursor {
        view.insert(
            "hydra:previous".to_owned(),
            Value::String(format!("{collection_iri}?cursor={prev}")),
        );
    }
    if let Some(next) = next_cursor {
        view.insert(
            "hydra:next".to_owned(),
            Value::String(format!("{collection_iri}?cursor={next}")),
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

fn page_iri(base: &str, page: u64) -> String {
    if base.contains('?') {
        format!("{base}&page={page}")
    } else {
        format!("{base}?page={page}")
    }
}

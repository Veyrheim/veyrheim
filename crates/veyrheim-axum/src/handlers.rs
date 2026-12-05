//! Typed Axum handlers implementing Veyrheim's end-to-end request pipelines.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post};
use http::HeaderMap;
use veyrheim_core::{
    ApiError, ApiResource, CollectionContext, ErasedCollectionProvider, ErasedItemProvider,
    ErasedProcessor, ItemContext, OperationMetadata, PaginationConfig, PaginationInput,
    ProcessContext, ResolvedOperation, ResolvedResourceOperations, UriVariables,
};
use veyrheim_jsonld::{ContextMode, serialize_collection, serialize_item};

use crate::negotiation::{
    ExpectedContentType, NegotiationConfig, check_accept, check_content_type,
};
use crate::response::{created_jsonld_response, finish, jsonld_response, no_content_response};

/// Runtime settings shared by all generated operation handlers.
#[derive(Debug, Clone, Copy)]
pub struct RuntimeConfig {
    /// Content negotiation settings.
    pub negotiation: NegotiationConfig,
    /// JSON-LD `@context` mode.
    pub context_mode: ContextMode,
}

/// Registers every resolved operation of `R` into the path-grouped `MethodRouter` map so multiple
/// HTTP methods sharing a URI template (e.g. `GET` + `POST` on `/books`) merge cleanly in Axum 0.8.
pub fn mount_resource_operations<R: ApiResource>(
    resolved: ResolvedResourceOperations<R>,
    runtime: RuntimeConfig,
    routes: &mut BTreeMap<String, MethodRouter>,
) {
    let pagination_config = resolved.metadata.pagination;

    for op in resolved.operations {
        match op {
            ResolvedOperation::Get { metadata, provider } => {
                let handler = make_get_handler(metadata, provider, runtime);
                merge_route(routes, metadata.uri_template, get(handler));
            }
            ResolvedOperation::GetCollection { metadata, provider } => {
                let handler =
                    make_get_collection_handler(metadata, pagination_config, provider, runtime);
                merge_route(routes, metadata.uri_template, get(handler));
            }
            ResolvedOperation::Post {
                metadata,
                processor,
            } => {
                let handler = make_post_handler(metadata, processor, runtime);
                merge_route(routes, metadata.uri_template, post(handler));
            }
            ResolvedOperation::Patch {
                metadata,
                provider,
                processor,
            } => {
                let handler = make_patch_handler(metadata, provider, processor, runtime);
                merge_route(routes, metadata.uri_template, patch(handler));
            }
            ResolvedOperation::Delete {
                metadata,
                provider,
                processor,
            } => {
                let handler = make_delete_handler(metadata, provider, processor, runtime);
                merge_route(routes, metadata.uri_template, delete(handler));
            }
        }
    }
}

fn merge_route(
    routes: &mut BTreeMap<String, MethodRouter>,
    uri_template: &str,
    method_router: MethodRouter,
) {
    let key = uri_template.to_owned();
    if let Some(existing) = routes.remove(&key) {
        routes.insert(key, existing.merge(method_router));
    } else {
        routes.insert(key, method_router);
    }
}

fn make_get_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(
    HeaderMap,
    Path<String>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>| {
        let provider = Arc::clone(&provider);
        Box::pin(
            async move { finish(handle_get(headers, &raw_id, metadata, provider, runtime).await) },
        )
    }
}

async fn handle_get<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let ctx = ItemContext::<R, R::UriVariables>::new(vars, metadata, None);
    let item = provider.provide_erased(&ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let body = serialize_item(&item, runtime.context_mode)?;
    Ok(jsonld_response(metadata.status_code, &body))
}

fn make_get_collection_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
    runtime: RuntimeConfig,
) -> impl Fn(
    HeaderMap,
    RawQuery,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap, RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        Box::pin(async move {
            finish(
                handle_get_collection(
                    headers,
                    raw_query.as_deref(),
                    metadata,
                    pagination_config,
                    provider,
                    runtime,
                )
                .await,
            )
        })
    }
}

async fn handle_get_collection<R: ApiResource>(
    headers: HeaderMap,
    raw_query: Option<&str>,
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
    runtime: RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let (raw_page, raw_items_per_page) = parse_pagination_query(raw_query)?;
    let pagination = PaginationInput::from_query(raw_page, raw_items_per_page, pagination_config)?;
    let ctx = CollectionContext::<R, ()>::new((), pagination, metadata, None);
    let page = provider.provide_erased(&ctx).await?;
    let body = serialize_collection(&page, R::METADATA.base_path, runtime.context_mode)?;
    Ok(jsonld_response(metadata.status_code, &body))
}

fn make_post_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Bytes) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap, body: Bytes| {
        let processor = Arc::clone(&processor);
        Box::pin(
            async move { finish(handle_post(headers, &body, metadata, processor, runtime).await) },
        )
    }
}

async fn handle_post<R: ApiResource>(
    headers: HeaderMap,
    body: &[u8],
    metadata: &'static OperationMetadata,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    check_content_type(&headers, ExpectedContentType::JsonLd, runtime.negotiation)?;

    let dto: R::WriteDto = serde_json::from_slice(body)
        .map_err(|err| ApiError::bad_request(format!("Invalid JSON-LD request body: {err}")))?;
    let resource = R::from_write_dto(dto)?;

    let ctx = ProcessContext::<R, R::UriVariables>::new(None, None, metadata, None);
    match processor.process_erased(resource, &ctx).await? {
        Some(created) => {
            let iri = created.iri();
            let payload = serialize_item(&created, runtime.context_mode)?;
            Ok(created_jsonld_response(&iri, &payload))
        }
        None => Ok(no_content_response()),
    }
}

fn make_patch_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(
    HeaderMap,
    Path<String>,
    Bytes,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        Box::pin(async move {
            finish(
                handle_patch(
                    headers, &raw_id, &body, metadata, provider, processor, runtime,
                )
                .await,
            )
        })
    }
}

async fn handle_patch<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    body: &[u8],
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    check_content_type(
        &headers,
        ExpectedContentType::MergePatch,
        runtime.negotiation,
    )?;

    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let item_ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, None);
    let mut current = provider.provide_erased(&item_ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let previous = current.clone();

    let patch_dto: R::PatchDto = serde_json::from_slice(body)
        .map_err(|err| ApiError::bad_request(format!("Invalid merge-patch payload: {err}")))?;
    current.apply_patch_dto(patch_dto)?;

    let process_ctx =
        ProcessContext::<R, R::UriVariables>::new(Some(vars), Some(previous), metadata, None);
    match processor.process_erased(current, &process_ctx).await? {
        Some(updated) => {
            let payload = serialize_item(&updated, runtime.context_mode)?;
            Ok(jsonld_response(metadata.status_code, &payload))
        }
        None => Ok(no_content_response()),
    }
}

fn make_delete_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(
    HeaderMap,
    Path<String>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        Box::pin(async move {
            finish(handle_delete(headers, &raw_id, metadata, provider, processor, runtime).await)
        })
    }
}

async fn handle_delete<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let item_ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, None);
    let current = provider.provide_erased(&item_ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let previous = current.clone();

    let process_ctx =
        ProcessContext::<R, R::UriVariables>::new(Some(vars), Some(previous), metadata, None);
    let _ = processor.process_erased(current, &process_ctx).await?;
    Ok(no_content_response())
}

fn parse_pagination_query(raw_query: Option<&str>) -> Result<(Option<u64>, Option<u64>), ApiError> {
    let Some(query) = raw_query else {
        return Ok((None, None));
    };

    let mut page: Option<u64> = None;
    let mut items_per_page: Option<u64> = None;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "page" => {
                let parsed = value.parse::<u64>().map_err(|_| {
                    ApiError::bad_request(format!(
                        "Invalid integer value `{value}` for query parameter `page`."
                    ))
                })?;
                page = Some(parsed);
            }
            "itemsPerPage" => {
                let parsed = value.parse::<u64>().map_err(|_| {
                    ApiError::bad_request(format!(
                        "Invalid integer value `{value}` for query parameter `itemsPerPage`."
                    ))
                })?;
                items_per_page = Some(parsed);
            }
            _ => {}
        }
    }

    Ok((page, items_per_page))
}

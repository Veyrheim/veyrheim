//! Typed Axum handlers implementing Veyrheim's end-to-end request pipelines.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use http::{HeaderMap, HeaderValue};
use veyrheim_core::{
    ApiError, ApiResource, CollectionContext, ErasedCollectionProvider, ErasedItemProvider,
    ErasedProcessor, ErasedSubresourceCollectionProvider, ItemContext, OperationMetadata,
    PaginationConfig, PaginationInput, ProcessContext, QueryParams, ResolvedOperation,
    ResolvedResourceOperations, ResourceFilters, StatusCode, UriVariables, ValidationContext,
    parse_sparse_fields,
};
use veyrheim_jsonld::{
    ContextMode, SerializeOptions, serialize_collection_with_options, serialize_item_with_options,
};

use crate::negotiation::{
    ExpectedContentType, NegotiationConfig, check_accept, check_content_type,
};
use crate::response::{created_jsonld_response, empty_response, finish_operation, jsonld_response};

type BoxHandlerFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

/// Runtime settings shared by all generated operation handlers.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    /// Content negotiation settings.
    pub negotiation: NegotiationConfig,
    /// JSON-LD `@context` mode.
    pub context_mode: ContextMode,
    /// Pre-formatted RFC 8288 Hydra `Link` header (`</docs.jsonld>; rel="..."`).
    pub hydra_link_header: Option<HeaderValue>,
}

/// Registers every resolved operation of `R` into the path-grouped `MethodRouter` map so multiple
/// HTTP methods sharing a URI template (e.g. `GET` + `POST` on `/books`, or `GET` + `PUT` +
/// `PATCH` + `DELETE` on `/books/{id}`) merge cleanly in Axum 0.8.
pub fn mount_resource_operations<R: ApiResource>(
    resolved: ResolvedResourceOperations<R>,
    runtime: &RuntimeConfig,
    routes: &mut BTreeMap<String, MethodRouter>,
) {
    let pagination_config = resolved.metadata.pagination;

    for op in resolved.operations {
        match op {
            ResolvedOperation::Get {
                metadata, provider, ..
            } => {
                let handler = make_get_handler(metadata, provider, runtime.clone());
                merge_route(routes, metadata.uri_template, get(handler));
            }
            ResolvedOperation::GetCollection {
                metadata, provider, ..
            } => {
                let handler = make_get_collection_handler(
                    metadata,
                    pagination_config,
                    provider,
                    runtime.clone(),
                );
                merge_route(routes, metadata.uri_template, get(handler));
            }
            ResolvedOperation::SubresourceGetCollection {
                metadata, provider, ..
            } => {
                let handler = make_subresource_collection_handler(
                    metadata,
                    pagination_config,
                    provider,
                    runtime.clone(),
                );
                merge_route(routes, metadata.uri_template, get(handler));
            }
            ResolvedOperation::Post {
                metadata,
                processor,
                ..
            } => {
                let handler = make_post_handler(metadata, processor, runtime.clone());
                merge_route(routes, metadata.uri_template, post(handler));
            }
            ResolvedOperation::Put {
                metadata,
                provider,
                processor,
                ..
            } => {
                let handler = make_put_handler(metadata, provider, processor, runtime.clone());
                merge_route(routes, metadata.uri_template, put(handler));
            }
            ResolvedOperation::Patch {
                metadata,
                provider,
                processor,
                ..
            } => {
                let handler = make_patch_handler(metadata, provider, processor, runtime.clone());
                merge_route(routes, metadata.uri_template, patch(handler));
            }
            ResolvedOperation::Delete {
                metadata,
                provider,
                processor,
                ..
            } => {
                let handler = make_delete_handler(metadata, provider, processor, runtime.clone());
                merge_route(routes, metadata.uri_template, delete(handler));
            }
            ResolvedOperation::TypedWrite { .. } | ResolvedOperation::Custom { .. } => {}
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
) -> impl Fn(HeaderMap, Path<String>, RawQuery) -> BoxHandlerFuture + Clone + Send + Sync + 'static
{
    move |headers: HeaderMap, Path(raw_id): Path<String>, RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_get(
                    headers,
                    &raw_id,
                    raw_query.as_deref(),
                    metadata,
                    provider,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
            )
        })
    }
}

async fn handle_get<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    raw_query: Option<&str>,
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let query = QueryParams::parse(raw_query);
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let ctx = ItemContext::<R, R::UriVariables>::new(vars, metadata, None);
    let item = provider.provide_erased(&ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let options = SerializeOptions {
        context_mode: runtime.context_mode,
        operation_name: Some(metadata.name),
        sparse_fields: sparse_fields.as_deref(),
        hidden_properties: None,
        max_depth: None,
    };
    let body = serialize_item_with_options(&item, &options)?;
    Ok(jsonld_response(metadata.status_code, &body))
}

fn make_get_collection_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, RawQuery) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_get_collection(
                    headers,
                    raw_query.as_deref(),
                    metadata,
                    pagination_config,
                    provider,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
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
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let query = QueryParams::parse(raw_query);
    let pagination = PaginationInput::from_query_params(&query, pagination_config)?;
    let filters = R::Filters::parse_query(&query)?;
    let order = R::Filters::parse_order(&query)?;
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;

    let ctx =
        CollectionContext::<R, ()>::with_query((), filters, order, pagination, metadata, None);
    let page = provider.provide_erased(&ctx).await?;
    let options = SerializeOptions {
        context_mode: runtime.context_mode,
        operation_name: Some(metadata.name),
        sparse_fields: sparse_fields.as_deref(),
        hidden_properties: None,
        max_depth: None,
    };
    let body = serialize_collection_with_options(&page, R::METADATA.base_path, &query, &options)?;
    Ok(jsonld_response(metadata.status_code, &body))
}

fn make_subresource_collection_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<HashMap<String, String>>, RawQuery) -> BoxHandlerFuture
+ Clone
+ Send
+ Sync
+ 'static {
    move |headers: HeaderMap,
          Path(path_params): Path<HashMap<String, String>>,
          RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_subresource_collection(
                    headers,
                    &path_params,
                    raw_query.as_deref(),
                    metadata,
                    pagination_config,
                    provider,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
            )
        })
    }
}

async fn handle_subresource_collection<R: ApiResource>(
    headers: HeaderMap,
    path_params: &HashMap<String, String>,
    raw_query: Option<&str>,
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    let query = QueryParams::parse(raw_query);
    let pagination = PaginationInput::from_query_params(&query, pagination_config)?;
    let filters = R::Filters::parse_query(&query)?;
    let order = R::Filters::parse_order(&query)?;
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;

    let segments: Vec<(&str, &str)> = path_params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let page = provider
        .provide_subresource(&segments, filters, order, pagination, metadata, None)
        .await?;

    let resolved_iri = resolve_uri_template(metadata.uri_template, path_params);
    let options = SerializeOptions {
        context_mode: runtime.context_mode,
        operation_name: Some(metadata.name),
        sparse_fields: sparse_fields.as_deref(),
        hidden_properties: None,
        max_depth: None,
    };
    let body = serialize_collection_with_options(&page, &resolved_iri, &query, &options)?;
    Ok(jsonld_response(metadata.status_code, &body))
}

fn resolve_uri_template(template: &str, params: &HashMap<String, String>) -> String {
    let mut resolved = template.to_owned();
    for (key, value) in params {
        resolved = resolved.replace(&format!("{{{key}}}"), value);
    }
    resolved
}

fn make_post_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Bytes) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, body: Bytes| {
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_post(headers, &body, metadata, processor, &runtime).await,
                metadata,
                link.as_ref(),
            )
        })
    }
}

async fn handle_post<R: ApiResource>(
    headers: HeaderMap,
    body: &[u8],
    metadata: &'static OperationMetadata,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    check_content_type(&headers, ExpectedContentType::JsonLd, runtime.negotiation)?;

    let resource = R::from_write_bytes_for_operation(metadata.name, body)?;
    let val_ctx = ValidationContext::new(metadata.validation_groups);
    resource
        .validate_resource(&val_ctx)
        .map_err(ApiError::validation)?;

    let ctx = ProcessContext::<R, R::UriVariables>::new(None, None, metadata, None);
    if let Some(created) = processor.process_erased(resource, &ctx).await? {
        let iri = created.iri();
        let options = SerializeOptions {
            context_mode: runtime.context_mode,
            operation_name: Some(metadata.name),
            sparse_fields: None,
            hidden_properties: None,
            max_depth: None,
        };
        let payload = serialize_item_with_options(&created, &options)?;
        Ok(created_jsonld_response(
            metadata.status_code,
            &iri,
            &payload,
        ))
    } else {
        let status = if metadata.status_code == StatusCode::CREATED {
            StatusCode::NO_CONTENT
        } else {
            metadata.status_code
        };
        Ok(empty_response(status))
    }
}

fn make_put_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<String>, Bytes) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_put(
                    headers, &raw_id, &body, metadata, provider, processor, &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
            )
        })
    }
}

async fn handle_put<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    body: &[u8],
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    check_content_type(&headers, ExpectedContentType::JsonLd, runtime.negotiation)?;

    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let item_ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, None);
    let mut current = provider.provide_erased(&item_ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let previous = current.clone();

    current.apply_write_bytes_for_operation(metadata.name, body)?;
    let val_ctx = ValidationContext::new(metadata.validation_groups);
    current
        .validate_resource(&val_ctx)
        .map_err(ApiError::validation)?;

    let process_ctx =
        ProcessContext::<R, R::UriVariables>::new(Some(vars), Some(previous), metadata, None);
    if let Some(updated) = processor.process_erased(current, &process_ctx).await? {
        let options = SerializeOptions {
            context_mode: runtime.context_mode,
            operation_name: Some(metadata.name),
            sparse_fields: None,
            hidden_properties: None,
            max_depth: None,
        };
        let payload = serialize_item_with_options(&updated, &options)?;
        Ok(jsonld_response(metadata.status_code, &payload))
    } else {
        let status = if metadata.status_code == StatusCode::OK {
            StatusCode::NO_CONTENT
        } else {
            metadata.status_code
        };
        Ok(empty_response(status))
    }
}

fn make_patch_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<String>, Bytes) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_patch(
                    headers, &raw_id, &body, metadata, provider, processor, &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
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
    runtime: &RuntimeConfig,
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

    current.apply_patch_bytes_for_operation(metadata.name, body)?;
    let val_ctx = ValidationContext::new(metadata.validation_groups);
    current
        .validate_resource(&val_ctx)
        .map_err(ApiError::validation)?;

    let process_ctx =
        ProcessContext::<R, R::UriVariables>::new(Some(vars), Some(previous), metadata, None);
    if let Some(updated) = processor.process_erased(current, &process_ctx).await? {
        let options = SerializeOptions {
            context_mode: runtime.context_mode,
            operation_name: Some(metadata.name),
            sparse_fields: None,
            hidden_properties: None,
            max_depth: None,
        };
        let payload = serialize_item_with_options(&updated, &options)?;
        Ok(jsonld_response(metadata.status_code, &payload))
    } else {
        let status = if metadata.status_code == StatusCode::OK {
            StatusCode::NO_CONTENT
        } else {
            metadata.status_code
        };
        Ok(empty_response(status))
    }
}

fn make_delete_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<String>) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_delete(headers, &raw_id, metadata, provider, processor, &runtime).await,
                metadata,
                link.as_ref(),
            )
        })
    }
}

async fn handle_delete<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    runtime: &RuntimeConfig,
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
    Ok(empty_response(metadata.status_code))
}

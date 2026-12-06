//! HTTP request handlers for typed DTO write operations (`input` / `output`) and user-defined
//! `custom(...)` operations.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::{
    ApiError, ApiResource, CollectionContext, ErasedCollectionProvider, ErasedItemProvider,
    ErasedTypedProcessor, HookStage, HttpMethod, ItemContext, OperationGuards, OperationMetadata,
    PaginationConfig, Principal, QueryParams, StatusCode, TypedResult, UriVariables,
    parse_sparse_fields,
};
use crate::jsonld::serialize_custom_dto_with_prefix;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use http::HeaderMap;

use crate::http::handlers::{
    BoxHandlerFuture, OpContext, RuntimeConfig, authenticate_request, enforce_security,
    parse_collection_query, run_hook, serialize_secured_collection, serialize_secured_item,
};
use crate::http::negotiation::{ExpectedContentType, check_accept, check_content_type};
use crate::http::response::{
    created_jsonld_response, empty_response, finish_operation_with_prefix, jsonld_response,
};

/// Builds the HTTP [`MethodRouter`] for a `TypedWrite` (`POST` / `PUT` / `PATCH` with custom
/// `input` and/or `output` DTO).
pub fn make_typed_write_route<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    processor: Arc<dyn ErasedTypedProcessor<R>>,
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> MethodRouter {
    let op = OpContext {
        metadata,
        guards,
        runtime,
    };
    let has_id = metadata.uri_template.contains("{id}");
    if has_id {
        let handler = move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
            let provider = provider.clone();
            let processor = Arc::clone(&processor);
            let op = op.clone();
            Box::pin(async move {
                let link = op.runtime.hydra_link_header.clone();
                finish_operation_with_prefix(
                    handle_typed_write(headers, Some(&raw_id), &body, provider, processor, &op)
                        .await,
                    op.metadata,
                    link.as_ref(),
                    &op.runtime.api_prefix,
                )
            }) as BoxHandlerFuture
        };
        route_for_method(metadata.method, handler)
    } else {
        let handler = move |headers: HeaderMap, body: Bytes| {
            let provider = provider.clone();
            let processor = Arc::clone(&processor);
            let op = op.clone();
            Box::pin(async move {
                let link = op.runtime.hydra_link_header.clone();
                finish_operation_with_prefix(
                    handle_typed_write(headers, None, &body, provider, processor, &op).await,
                    op.metadata,
                    link.as_ref(),
                    &op.runtime.api_prefix,
                )
            }) as BoxHandlerFuture
        };
        route_for_method(metadata.method, handler)
    }
}

struct CustomHandlers<R: ApiResource> {
    pagination_config: PaginationConfig,
    item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    collection_provider: Option<Arc<dyn ErasedCollectionProvider<R, ()>>>,
    processor: Option<Arc<dyn ErasedTypedProcessor<R>>>,
}

impl<R: ApiResource> Clone for CustomHandlers<R> {
    fn clone(&self) -> Self {
        Self {
            pagination_config: self.pagination_config,
            item_provider: self.item_provider.clone(),
            collection_provider: self.collection_provider.clone(),
            processor: self.processor.clone(),
        }
    }
}

/// Builds the HTTP [`MethodRouter`] for a user-defined `custom(...)` operation.
#[allow(clippy::too_many_arguments)]
pub fn make_custom_route<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    collection_provider: Option<Arc<dyn ErasedCollectionProvider<R, ()>>>,
    processor: Option<Arc<dyn ErasedTypedProcessor<R>>>,
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> MethodRouter {
    let op = OpContext {
        metadata,
        guards,
        runtime,
    };
    let handlers = CustomHandlers {
        pagination_config,
        item_provider,
        collection_provider,
        processor,
    };
    let handler = move |headers: HeaderMap,
                        Path(path_params): Path<HashMap<String, String>>,
                        RawQuery(raw_query): RawQuery,
                        body: Bytes| {
        let handlers = handlers.clone();
        let op = op.clone();
        Box::pin(async move {
            let link = op.runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_custom(
                    headers,
                    &path_params,
                    raw_query.as_deref(),
                    &body,
                    handlers,
                    &op,
                )
                .await,
                op.metadata,
                link.as_ref(),
                &op.runtime.api_prefix,
            )
        }) as BoxHandlerFuture
    };

    route_for_method(metadata.method, handler)
}

async fn handle_typed_write<R: ApiResource>(
    headers: HeaderMap,
    raw_id: Option<&str>,
    body: &[u8],
    provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    processor: Arc<dyn ErasedTypedProcessor<R>>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    check_accept(&headers, runtime.negotiation)?;
    let expected_ct = if metadata.method == HttpMethod::Patch {
        ExpectedContentType::MergePatch
    } else {
        ExpectedContentType::JsonLd
    };
    check_content_type(&headers, expected_ct, runtime.negotiation)?;

    let user = authenticate_request(&headers, runtime).await?;
    run_hook(
        runtime,
        HookStage::PreRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    let (vars, previous) =
        load_optional_previous(raw_id, provider, metadata, user.as_ref()).await?;
    if previous.is_some() {
        run_hook(
            runtime,
            HookStage::PostRead,
            R::METADATA,
            metadata,
            user.as_ref(),
            None,
        )
        .await?;
    }

    enforce_security(
        runtime,
        metadata.security,
        op.guards.security_fn,
        metadata,
        previous.as_ref(),
        previous.as_ref(),
        user.as_ref(),
    )
    .await?;

    run_hook(
        runtime,
        HookStage::PreDeserialize,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    run_hook(
        runtime,
        HookStage::PreProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    let result = processor
        .execute_typed(body, vars, previous.clone(), metadata, user.clone())
        .await?;

    run_hook(
        runtime,
        HookStage::PostProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    encode_typed_result(result, metadata, user.as_ref(), runtime).await
}

async fn handle_custom<R: ApiResource>(
    headers: HeaderMap,
    path_params: &HashMap<String, String>,
    raw_query: Option<&str>,
    body: &[u8],
    handlers: CustomHandlers<R>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    check_accept(&headers, runtime.negotiation)?;
    if !body.is_empty()
        && matches!(
            metadata.method,
            HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
        )
    {
        let expected_ct = if metadata.method == HttpMethod::Patch {
            ExpectedContentType::MergePatch
        } else {
            ExpectedContentType::JsonLd
        };
        check_content_type(&headers, expected_ct, runtime.negotiation)?;
    }

    let user = authenticate_request(&headers, runtime).await?;
    run_hook(
        runtime,
        HookStage::PreRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    let raw_id = path_params.get("id").map(String::as_str);

    if let Some(proc_adapter) = handlers.processor {
        return handle_custom_processor(
            raw_id,
            body,
            handlers.item_provider,
            proc_adapter,
            user,
            op,
        )
        .await;
    }

    if let Some(prov) = handlers.item_provider {
        return handle_custom_item_get(raw_id, raw_query, prov, user, op).await;
    }

    if let Some(prov) = handlers.collection_provider {
        return handle_custom_collection_get(raw_query, handlers.pagination_config, prov, user, op)
            .await;
    }

    Err(ApiError::internal(
        "Custom operation has no bound provider or processor.",
    ))
}

async fn handle_custom_processor<R: ApiResource>(
    raw_id: Option<&str>,
    body: &[u8],
    item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    proc_adapter: Arc<dyn ErasedTypedProcessor<R>>,
    user: Option<Principal>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    let (vars, previous) =
        load_optional_previous(raw_id, item_provider, metadata, user.as_ref()).await?;
    if previous.is_some() {
        run_hook(
            runtime,
            HookStage::PostRead,
            R::METADATA,
            metadata,
            user.as_ref(),
            None,
        )
        .await?;
    }
    enforce_security(
        runtime,
        metadata.security,
        op.guards.security_fn,
        metadata,
        previous.as_ref(),
        previous.as_ref(),
        user.as_ref(),
    )
    .await?;
    run_hook(
        runtime,
        HookStage::PreProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let out = proc_adapter
        .execute_typed(body, vars, previous, metadata, user.clone())
        .await?;
    run_hook(
        runtime,
        HookStage::PostProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    encode_typed_result(out, metadata, user.as_ref(), runtime).await
}

async fn handle_custom_item_get<R: ApiResource>(
    raw_id: Option<&str>,
    raw_query: Option<&str>,
    prov: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    user: Option<Principal>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    let raw = raw_id.ok_or_else(|| ApiError::bad_request("Missing `{id}` path segment."))?;
    let vars = R::UriVariables::parse_single_segment(raw)?;
    let ctx = ItemContext::<R, R::UriVariables>::new(vars, metadata, user.clone());
    let item = prov.provide_erased(&ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!("{} `{raw}` was not found.", R::METADATA.short_name))
    })?;
    run_hook(
        runtime,
        HookStage::PostRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    enforce_security(
        runtime,
        metadata.security,
        op.guards.security_fn,
        metadata,
        Some(&item),
        None,
        user.as_ref(),
    )
    .await?;
    let query = QueryParams::parse(raw_query);
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    let payload = serialize_secured_item(
        &item,
        metadata,
        user.as_ref(),
        sparse_fields.as_deref(),
        runtime,
    )
    .await?;
    Ok(jsonld_response(metadata.status_code, &payload))
}

async fn handle_custom_collection_get<R: ApiResource>(
    raw_query: Option<&str>,
    pagination_config: PaginationConfig,
    prov: Arc<dyn ErasedCollectionProvider<R, ()>>,
    user: Option<Principal>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    enforce_security::<R>(
        runtime,
        metadata.security,
        op.guards.security_fn,
        metadata,
        None,
        None,
        user.as_ref(),
    )
    .await?;
    let parsed = parse_collection_query::<R>(raw_query, pagination_config)?;
    let ctx = CollectionContext::<R, ()>::with_query(
        (),
        parsed.filters,
        parsed.order,
        parsed.pagination,
        metadata,
        user.clone(),
    );
    let page = prov.provide_erased(&ctx).await?;
    run_hook(
        runtime,
        HookStage::PostRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let payload = serialize_secured_collection(
        &page,
        metadata.uri_template,
        &parsed.query,
        parsed.sparse_fields.as_deref(),
        op,
        user.as_ref(),
    )
    .await?;
    Ok(jsonld_response(metadata.status_code, &payload))
}

async fn load_optional_previous<R: ApiResource>(
    raw_id: Option<&str>,
    provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    metadata: &'static OperationMetadata,
    user: Option<&Principal>,
) -> Result<(Option<R::UriVariables>, Option<R>), ApiError> {
    let Some(raw) = raw_id else {
        return Ok((None, None));
    };
    let vars = R::UriVariables::parse_single_segment(raw)?;
    let Some(prov) = provider else {
        return Ok((Some(vars), None));
    };
    let ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, user.cloned());
    let item = prov.provide_erased(&ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!("{} `{raw}` was not found.", R::METADATA.short_name))
    })?;
    Ok((Some(vars), Some(item)))
}

async fn encode_typed_result<R: ApiResource>(
    result: Option<TypedResult<R>>,
    metadata: &'static OperationMetadata,
    user: Option<&Principal>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    match result {
        Some(TypedResult::Resource(resource)) => {
            let iri = resource.iri();
            let payload = serialize_secured_item(&resource, metadata, user, None, runtime).await?;
            if metadata.method == HttpMethod::Post {
                Ok(created_jsonld_response(
                    metadata.status_code,
                    &iri,
                    &payload,
                ))
            } else {
                Ok(jsonld_response(metadata.status_code, &payload))
            }
        }
        Some(TypedResult::CustomDto(dto_val)) => {
            let payload = serialize_custom_dto_with_prefix(
                R::METADATA,
                dto_val,
                runtime.context_mode,
                &runtime.api_prefix,
                &runtime.hydra_docs_path,
            );
            Ok(jsonld_response(metadata.status_code, &payload))
        }
        None => {
            let status = if metadata.status_code == StatusCode::CREATED
                || metadata.status_code == StatusCode::OK
            {
                StatusCode::NO_CONTENT
            } else {
                metadata.status_code
            };
            Ok(empty_response(status))
        }
    }
}

fn route_for_method<H, T>(method: HttpMethod, handler: H) -> MethodRouter
where
    H: axum::handler::Handler<T, ()>,
    T: 'static,
{
    match method {
        HttpMethod::Get => get(handler),
        HttpMethod::Post => post(handler),
        HttpMethod::Put => put(handler),
        HttpMethod::Patch => patch(handler),
        HttpMethod::Delete => delete(handler),
    }
}

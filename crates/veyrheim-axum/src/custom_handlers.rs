//! Axum request handlers for typed DTO write operations (`input` / `output`) and user-defined
//! `custom(...)` operations.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use http::HeaderMap;
use veyrheim_core::{
    ApiError, ApiResource, CollectionContext, ErasedCollectionProvider, ErasedItemProvider,
    ErasedTypedProcessor, HookStage, HttpMethod, ItemContext, OperationGuards, OperationMetadata,
    PaginationConfig, PaginationInput, Principal, QueryParams, ResourceFilters,
    SecurityCheckContext, SecurityEvaluator, StatusCode, TypedResult, UriVariables,
    parse_sparse_fields,
};
use veyrheim_jsonld::{
    SerializeOptions, serialize_collection_with_options, serialize_custom_dto,
    serialize_item_with_options,
};

use crate::handlers::{BoxHandlerFuture, RuntimeConfig, authenticate_request, run_hook};
use crate::negotiation::{ExpectedContentType, check_accept, check_content_type};
use crate::response::{created_jsonld_response, empty_response, finish_operation, jsonld_response};

/// Builds the Axum [`MethodRouter`] for a `TypedWrite` (`POST` / `PUT` / `PATCH` with custom
/// `input` and/or `output` DTO).
pub fn make_typed_write_route<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    processor: Arc<dyn ErasedTypedProcessor<R>>,
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> MethodRouter {
    let has_id = metadata.uri_template.contains("{id}");
    if has_id {
        let handler = move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
            let provider = provider.clone();
            let processor = Arc::clone(&processor);
            let runtime = runtime.clone();
            Box::pin(async move {
                let link = runtime.hydra_link_header.clone();
                finish_operation(
                    handle_typed_write(
                        headers,
                        Some(&raw_id),
                        &body,
                        metadata,
                        provider,
                        processor,
                        guards,
                        &runtime,
                    )
                    .await,
                    metadata,
                    link.as_ref(),
                )
            }) as BoxHandlerFuture
        };
        route_for_method(metadata.method, handler)
    } else {
        let handler = move |headers: HeaderMap, body: Bytes| {
            let provider = provider.clone();
            let processor = Arc::clone(&processor);
            let runtime = runtime.clone();
            Box::pin(async move {
                let link = runtime.hydra_link_header.clone();
                finish_operation(
                    handle_typed_write(
                        headers, None, &body, metadata, provider, processor, guards, &runtime,
                    )
                    .await,
                    metadata,
                    link.as_ref(),
                )
            }) as BoxHandlerFuture
        };
        route_for_method(metadata.method, handler)
    }
}

/// Builds the Axum [`MethodRouter`] for a user-defined `custom(...)` operation.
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
    let handler = move |headers: HeaderMap,
                        Path(path_params): Path<HashMap<String, String>>,
                        RawQuery(raw_query): RawQuery,
                        body: Bytes| {
        let item_provider = item_provider.clone();
        let collection_provider = collection_provider.clone();
        let processor = processor.clone();
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation(
                handle_custom(
                    headers,
                    &path_params,
                    raw_query.as_deref(),
                    &body,
                    metadata,
                    pagination_config,
                    item_provider,
                    collection_provider,
                    processor,
                    guards,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
            )
        }) as BoxHandlerFuture
    };

    route_for_method(metadata.method, handler)
}

#[allow(clippy::too_many_arguments)]
async fn handle_typed_write<R: ApiResource>(
    headers: HeaderMap,
    raw_id: Option<&str>,
    body: &[u8],
    metadata: &'static OperationMetadata,
    provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    processor: Arc<dyn ErasedTypedProcessor<R>>,
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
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

    enforce_security_with_subject(
        runtime,
        metadata.security,
        guards.security_fn,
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

#[allow(clippy::too_many_arguments)]
async fn handle_custom<R: ApiResource>(
    headers: HeaderMap,
    path_params: &HashMap<String, String>,
    raw_query: Option<&str>,
    body: &[u8],
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    collection_provider: Option<Arc<dyn ErasedCollectionProvider<R, ()>>>,
    processor: Option<Arc<dyn ErasedTypedProcessor<R>>>,
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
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

    if let Some(proc_adapter) = processor {
        return handle_custom_processor(
            raw_id,
            body,
            metadata,
            item_provider,
            proc_adapter,
            guards,
            user,
            runtime,
        )
        .await;
    }

    if let Some(prov) = item_provider {
        return handle_custom_item_get(raw_id, raw_query, metadata, prov, guards, user, runtime)
            .await;
    }

    if let Some(prov) = collection_provider {
        return handle_custom_collection_get(
            raw_query,
            metadata,
            pagination_config,
            prov,
            guards,
            user,
            runtime,
        )
        .await;
    }

    Err(ApiError::internal(
        "Custom operation has no bound provider or processor.",
    ))
}

#[allow(clippy::too_many_arguments)]
async fn handle_custom_processor<R: ApiResource>(
    raw_id: Option<&str>,
    body: &[u8],
    metadata: &'static OperationMetadata,
    item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
    proc_adapter: Arc<dyn ErasedTypedProcessor<R>>,
    guards: OperationGuards<R>,
    user: Option<Principal>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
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
    enforce_security_with_subject(
        runtime,
        metadata.security,
        guards.security_fn,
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
    metadata: &'static OperationMetadata,
    prov: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    guards: OperationGuards<R>,
    user: Option<Principal>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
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
    enforce_security_with_subject(
        runtime,
        metadata.security,
        guards.security_fn,
        metadata,
        Some(&item),
        None,
        user.as_ref(),
    )
    .await?;
    let hidden = runtime
        .security
        .hidden_properties(R::METADATA, Some(&item), user.as_ref())
        .await;
    let query = QueryParams::parse(raw_query);
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    let options = SerializeOptions {
        context_mode: runtime.context_mode,
        operation_name: Some(metadata.name),
        sparse_fields: sparse_fields.as_deref(),
        hidden_properties: (!hidden.is_empty()).then_some(hidden.as_slice()),
        max_depth: None,
    };
    let payload = serialize_item_with_options(&item, &options)?;
    Ok(jsonld_response(metadata.status_code, &payload))
}

async fn handle_custom_collection_get<R: ApiResource>(
    raw_query: Option<&str>,
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    prov: Arc<dyn ErasedCollectionProvider<R, ()>>,
    guards: OperationGuards<R>,
    user: Option<Principal>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    enforce_security_with_subject::<R>(
        runtime,
        metadata.security,
        guards.security_fn,
        metadata,
        None,
        None,
        user.as_ref(),
    )
    .await?;
    let query = QueryParams::parse(raw_query);
    let pagination = PaginationInput::from_query_params(&query, pagination_config)?;
    let filters = R::Filters::parse_query(&query)?;
    let order = R::Filters::parse_order(&query)?;
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    let ctx = CollectionContext::<R, ()>::with_query(
        (),
        filters,
        order,
        pagination,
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
    let hidden = runtime
        .security
        .hidden_properties(R::METADATA, None, user.as_ref())
        .await;
    let options = SerializeOptions {
        context_mode: runtime.context_mode,
        operation_name: Some(metadata.name),
        sparse_fields: sparse_fields.as_deref(),
        hidden_properties: (!hidden.is_empty()).then_some(hidden.as_slice()),
        max_depth: None,
    };
    let payload =
        serialize_collection_with_options(&page, metadata.uri_template, &query, &options)?;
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

async fn enforce_security_with_subject<R: ApiResource>(
    runtime: &RuntimeConfig,
    expr: Option<&veyrheim_core::SecurityExpr>,
    guard: Option<veyrheim_core::TypedSecurityGuard<R>>,
    metadata: &'static OperationMetadata,
    object: Option<&R>,
    previous_data: Option<&R>,
    user: Option<&Principal>,
) -> Result<(), ApiError> {
    let subject_any: Option<&(dyn std::any::Any + Send + Sync)> = object.map(|r| r as _);
    let prev_any: Option<&(dyn std::any::Any + Send + Sync)> = previous_data.map(|r| r as _);
    runtime
        .security
        .enforce(
            expr,
            R::METADATA.short_name,
            subject_any,
            prev_any,
            user,
            metadata.security_message,
        )
        .await?;
    let sec_ctx = SecurityCheckContext {
        user,
        object,
        previous_data,
        operation: metadata,
    };
    SecurityEvaluator::enforce_guard(guard, &sec_ctx, metadata.security_message)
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
            let hidden = runtime
                .security
                .hidden_properties(R::METADATA, Some(&resource), user)
                .await;
            let options = SerializeOptions {
                context_mode: runtime.context_mode,
                operation_name: Some(metadata.name),
                sparse_fields: None,
                hidden_properties: (!hidden.is_empty()).then_some(hidden.as_slice()),
                max_depth: None,
            };
            let payload = serialize_item_with_options(&resource, &options)?;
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
            let payload = serialize_custom_dto(R::METADATA, dto_val, runtime.context_mode);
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

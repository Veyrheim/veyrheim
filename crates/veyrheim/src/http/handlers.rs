//! Typed HTTP handlers implementing Veyrheim's end-to-end request pipelines (content negotiation,
//! authentication, lifecycle hooks, security rules/voters, validation, and JSON-LD serialization).

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::core::{
    ApiError, ApiResource, AuthRequest, CacheHeadersConfig, CollectionContext, ErasedAuthenticator,
    ErasedCollectionProvider, ErasedItemProvider, ErasedProcessor,
    ErasedSubresourceCollectionProvider, HookEvent, HookRegistry, HookStage, ItemContext,
    OperationGuards, OperationMetadata, OrderSpec, Page, PaginationConfig, PaginationInput,
    Principal, ProcessContext, QueryParams, ResolvedOperation, ResolvedResourceOperations,
    ResourceFilters, ResourceMetadata, SecurityCheckContext, SecurityEvaluator, SecurityExpr,
    StatusCode, TypedSecurityGuard, UriVariables, ValidationContext, parse_sparse_fields,
};
use crate::jsonld::{
    ContextMode, SerializeOptions, serialize_collection_with_options, serialize_item_with_options,
};
use axum::body::Bytes;
use axum::extract::{Path, RawQuery};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post, put};
use http::{HeaderMap, HeaderValue};
use serde_json::Value;

use crate::http::custom_handlers::{make_custom_route, make_typed_write_route};
use crate::http::negotiation::{
    ExpectedContentType, NegotiationConfig, check_accept, check_content_type,
};
use crate::http::response::{
    cached_jsonld_response, created_jsonld_response, empty_response, finish_operation_with_prefix,
    jsonld_response,
};

/// Boxed `Send` HTTP response future returned by generated HTTP handlers.
pub type BoxHandlerFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

/// Runtime settings shared by all generated operation handlers.
#[derive(Clone)]
pub struct RuntimeConfig {
    /// Content negotiation settings.
    pub negotiation: NegotiationConfig,
    /// JSON-LD `@context` mode.
    pub context_mode: ContextMode,
    /// Normalized API route prefix (`""` or `"/api"`).
    pub api_prefix: Arc<str>,
    /// Canonical Hydra documentation path (for example `"/docs.jsonld"` or `"/api/docs.jsonld"`).
    pub hydra_docs_path: Arc<str>,
    /// Pre-formatted RFC 8288 Hydra `Link` header (`</docs.jsonld>; rel="..."`).
    pub hydra_link_header: Option<HeaderValue>,
    /// Optional global default HTTP caching directives (overridden by resource/operation `cache`).
    pub default_cache_headers: Option<CacheHeadersConfig>,
    /// Optional pluggable [`crate::core::Authenticator`].
    pub authenticator: Option<Arc<dyn ErasedAuthenticator>>,
    /// Compiled security evaluator + registered [`crate::core::SecurityVoter`]s.
    pub security: SecurityEvaluator,
    /// Ordered [`crate::core::LifecycleHook`] registry.
    pub hooks: HookRegistry,
}

impl RuntimeConfig {
    /// Builds [`SerializeOptions`] inheriting this runtime's `@context` mode, API prefix, and
    /// Hydra documentation path.
    pub fn serialize_options<'a>(
        &'a self,
        operation_name: &'static str,
        sparse_fields: Option<&'a [String]>,
        hidden_properties: Option<&'a [&'static str]>,
    ) -> SerializeOptions<'a> {
        SerializeOptions {
            context_mode: self.context_mode,
            api_prefix: &self.api_prefix,
            docs_jsonld_path: Some(&self.hydra_docs_path),
            operation_name: Some(operation_name),
            sparse_fields,
            hidden_properties,
            max_depth: None,
        }
    }
}

/// Runs the configured [`crate::core::Authenticator`] against the incoming request headers.
///
/// # Errors
///
/// Propagates any [`ApiError`] returned by the authenticator (for example `401 Unauthorized` on an
/// invalid or expired JWT).
pub async fn authenticate_request(
    headers: &HeaderMap,
    runtime: &RuntimeConfig,
) -> Result<Option<Principal>, ApiError> {
    let Some(auth) = &runtime.authenticator else {
        return Ok(None);
    };
    let pairs: Vec<(String, String)> = headers
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|val| (k.as_str().to_owned(), val.to_owned()))
        })
        .collect();
    let auth_req = AuthRequest::new(pairs);
    auth.authenticate_erased(&auth_req).await
}

/// Invokes all registered lifecycle hooks for `stage` (fast-path no-op when none are registered).
///
/// # Errors
///
/// Propagates any [`ApiError`] returned by a hook.
pub async fn run_hook(
    runtime: &RuntimeConfig,
    stage: HookStage,
    resource: &'static ResourceMetadata,
    operation: &'static OperationMetadata,
    user: Option<&Principal>,
    payload: Option<&Value>,
) -> Result<(), ApiError> {
    if runtime.hooks.is_empty() {
        return Ok(());
    }
    let event = HookEvent {
        stage,
        resource,
        operation,
        user,
        payload,
    };
    runtime.hooks.run(&event).await
}

pub(crate) struct OpContext<R: ApiResource> {
    pub(crate) metadata: &'static OperationMetadata,
    pub(crate) guards: OperationGuards<R>,
    pub(crate) runtime: RuntimeConfig,
}

impl<R: ApiResource> OpContext<R> {
    pub(crate) const fn new(
        metadata: &'static OperationMetadata,
        guards: OperationGuards<R>,
        runtime: RuntimeConfig,
    ) -> Self {
        Self {
            metadata,
            guards,
            runtime,
        }
    }
}

impl<R: ApiResource> Clone for OpContext<R> {
    fn clone(&self) -> Self {
        Self {
            metadata: self.metadata,
            guards: self.guards,
            runtime: self.runtime.clone(),
        }
    }
}

pub(crate) struct ParsedCollectionQuery<R: ApiResource> {
    pub(crate) query: QueryParams,
    pub(crate) pagination: PaginationInput,
    pub(crate) filters: R::Filters,
    pub(crate) order: OrderSpec<<R::Filters as ResourceFilters>::Filterable>,
    pub(crate) sparse_fields: Option<Vec<String>>,
}

pub(crate) fn parse_collection_query<R: ApiResource>(
    raw_query: Option<&str>,
    pagination_config: PaginationConfig,
) -> Result<ParsedCollectionQuery<R>, ApiError> {
    let query = QueryParams::parse(raw_query);
    let pagination = PaginationInput::from_query_params(&query, pagination_config)?;
    let filters = R::Filters::parse_query(&query)?;
    let order = R::Filters::parse_order(&query)?;
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    Ok(ParsedCollectionQuery {
        query,
        pagination,
        filters,
        order,
        sparse_fields,
    })
}

pub(crate) async fn serialize_secured_collection<R: ApiResource>(
    page: &Page<R>,
    base_iri: &str,
    query: &QueryParams,
    sparse_fields: Option<&[String]>,
    op: &OpContext<R>,
    user: Option<&Principal>,
) -> Result<Value, ApiError> {
    let hidden = op
        .runtime
        .security
        .hidden_properties(R::METADATA, None, user)
        .await;
    let options = op.runtime.serialize_options(
        op.metadata.name,
        sparse_fields,
        (!hidden.is_empty()).then_some(hidden.as_slice()),
    );
    serialize_collection_with_options(page, base_iri, query, &options)
}

pub(crate) async fn enforce_security<R: ApiResource>(
    runtime: &RuntimeConfig,
    expr: Option<&SecurityExpr>,
    guard: Option<TypedSecurityGuard<R>>,
    metadata: &'static OperationMetadata,
    object: Option<&R>,
    previous_data: Option<&R>,
    user: Option<&Principal>,
) -> Result<(), ApiError> {
    let subject_any: Option<&(dyn Any + Send + Sync)> = object.map(|r| r as _);
    let prev_any: Option<&(dyn Any + Send + Sync)> = previous_data.map(|r| r as _);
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

/// Registers every resolved operation of `R` into the path-grouped `MethodRouter` map so multiple
/// HTTP methods sharing a URI template (e.g. `GET` + `POST` on `/books`, or `GET` + `PUT` +
/// `PATCH` + `DELETE` on `/books/{id}`) merge cleanly on the same path.
pub fn mount_resource_operations<R: ApiResource>(
    resolved: ResolvedResourceOperations<R>,
    runtime: &RuntimeConfig,
    routes: &mut BTreeMap<String, MethodRouter>,
) {
    let pag = resolved.metadata.pagination;
    for op in resolved.operations {
        let (path, method_router) = build_operation_route(op, pag, runtime.clone());
        merge_route(routes, path, method_router);
    }
}

fn build_operation_route<R: ApiResource>(
    op: ResolvedOperation<R>,
    pag: PaginationConfig,
    rt: RuntimeConfig,
) -> (&'static str, MethodRouter) {
    use ResolvedOperation as Op;
    match op {
        Op::Get {
            metadata,
            provider,
            guards,
        } => (
            metadata.uri_template,
            get(make_get_handler(metadata, provider, guards, rt)),
        ),
        Op::GetCollection {
            metadata,
            provider,
            guards,
        } => (
            metadata.uri_template,
            get(make_get_collection_handler(
                metadata, pag, provider, guards, rt,
            )),
        ),
        Op::SubresourceGetCollection {
            metadata,
            provider,
            guards,
        } => (
            metadata.uri_template,
            get(make_subresource_collection_handler(
                metadata, pag, provider, guards, rt,
            )),
        ),
        Op::Post {
            metadata,
            processor,
            guards,
        } => (
            metadata.uri_template,
            post(make_post_handler(metadata, processor, guards, rt)),
        ),
        Op::Put {
            metadata,
            provider,
            processor,
            guards,
        } => build_item_write_route(metadata, provider, processor, guards, rt, false),
        Op::Patch {
            metadata,
            provider,
            processor,
            guards,
        } => build_item_write_route(metadata, provider, processor, guards, rt, true),
        Op::Delete {
            metadata,
            provider,
            processor,
            guards,
        } => (
            metadata.uri_template,
            delete(make_delete_handler(
                metadata, provider, processor, guards, rt,
            )),
        ),
        Op::TypedWrite {
            metadata,
            provider,
            processor,
            guards,
        } => (
            metadata.uri_template,
            make_typed_write_route(metadata, provider, processor, guards, rt),
        ),
        Op::Custom {
            metadata,
            item_provider,
            collection_provider,
            processor,
            guards,
        } => (
            metadata.uri_template,
            make_custom_route(
                metadata,
                pag,
                item_provider,
                collection_provider,
                processor,
                guards,
                rt,
            ),
        ),
    }
}

fn build_item_write_route<R: ApiResource>(
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    guards: OperationGuards<R>,
    rt: RuntimeConfig,
    is_patch: bool,
) -> (&'static str, MethodRouter) {
    let handler = make_item_write_handler(
        OpContext::new(metadata, guards, rt),
        provider,
        processor,
        is_patch,
    );
    let router = if is_patch {
        patch(handler)
    } else {
        put(handler)
    };
    (metadata.uri_template, router)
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
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<String>, RawQuery) -> BoxHandlerFuture + Clone + Send + Sync + 'static
{
    move |headers: HeaderMap, Path(raw_id): Path<String>, RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_get(
                    headers,
                    &raw_id,
                    raw_query.as_deref(),
                    metadata,
                    provider,
                    guards,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
                &runtime.api_prefix,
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
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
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

    let query = QueryParams::parse(raw_query);
    let sparse_fields = parse_sparse_fields(&query, R::METADATA)?;
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let ctx = ItemContext::<R, R::UriVariables>::new(vars, metadata, user.clone());
    let item = provider.provide_erased(&ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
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
        guards.security_fn,
        metadata,
        Some(&item),
        None,
        user.as_ref(),
    )
    .await?;

    let body = serialize_secured_item(
        &item,
        metadata,
        user.as_ref(),
        sparse_fields.as_deref(),
        runtime,
    )
    .await?;
    let cache_cfg = effective_cache_headers(metadata, R::METADATA, runtime);
    Ok(cached_jsonld_response(
        &headers,
        metadata.status_code,
        &body,
        cache_cfg,
    ))
}

fn effective_cache_headers(
    op: &OperationMetadata,
    resource: &ResourceMetadata,
    runtime: &RuntimeConfig,
) -> Option<CacheHeadersConfig> {
    op.cache_headers
        .or(resource.cache_headers)
        .or(runtime.default_cache_headers)
}

fn make_get_collection_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, RawQuery) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_get_collection(
                    headers,
                    raw_query.as_deref(),
                    metadata,
                    pagination_config,
                    provider,
                    guards,
                    &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
                &runtime.api_prefix,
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
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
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
    enforce_security::<R>(
        runtime,
        metadata.security,
        guards.security_fn,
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
    let page = provider.provide_erased(&ctx).await?;
    run_hook(
        runtime,
        HookStage::PostRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    let op_ctx = OpContext {
        metadata,
        guards,
        runtime: runtime.clone(),
    };
    let body = serialize_secured_collection(
        &page,
        R::METADATA.base_path,
        &parsed.query,
        parsed.sparse_fields.as_deref(),
        &op_ctx,
        user.as_ref(),
    )
    .await?;
    let cache_cfg = effective_cache_headers(metadata, R::METADATA, runtime);
    Ok(cached_jsonld_response(
        &headers,
        metadata.status_code,
        &body,
        cache_cfg,
    ))
}

fn make_subresource_collection_handler<R: ApiResource>(
    metadata: &'static OperationMetadata,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<HashMap<String, String>>, RawQuery) -> BoxHandlerFuture
+ Clone
+ Send
+ Sync
+ 'static {
    let op = OpContext {
        metadata,
        guards,
        runtime,
    };
    move |headers: HeaderMap,
          Path(path_params): Path<HashMap<String, String>>,
          RawQuery(raw_query): RawQuery| {
        let provider = Arc::clone(&provider);
        let op = op.clone();
        Box::pin(async move {
            let link = op.runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_subresource_collection(
                    headers,
                    &path_params,
                    raw_query.as_deref(),
                    pagination_config,
                    provider,
                    &op,
                )
                .await,
                op.metadata,
                link.as_ref(),
                &op.runtime.api_prefix,
            )
        })
    }
}

async fn handle_subresource_collection<R: ApiResource>(
    headers: HeaderMap,
    path_params: &HashMap<String, String>,
    raw_query: Option<&str>,
    pagination_config: PaginationConfig,
    provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
    op: &OpContext<R>,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    check_accept(&headers, runtime.negotiation)?;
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
    let segments: Vec<(&str, &str)> = path_params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let page = provider
        .provide_subresource(
            &segments,
            parsed.filters,
            parsed.order,
            parsed.pagination,
            metadata,
            user.clone(),
        )
        .await?;
    run_hook(
        runtime,
        HookStage::PostRead,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    let resolved_iri = resolve_uri_template(metadata.uri_template, path_params);
    let body = serialize_secured_collection(
        &page,
        &resolved_iri,
        &parsed.query,
        parsed.sparse_fields.as_deref(),
        op,
        user.as_ref(),
    )
    .await?;
    let cache_cfg = effective_cache_headers(metadata, R::METADATA, runtime);
    Ok(cached_jsonld_response(
        &headers,
        metadata.status_code,
        &body,
        cache_cfg,
    ))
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
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Bytes) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, body: Bytes| {
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_post(headers, &body, metadata, processor, guards, &runtime).await,
                metadata,
                link.as_ref(),
                &runtime.api_prefix,
            )
        })
    }
}

async fn handle_post<R: ApiResource>(
    headers: HeaderMap,
    body: &[u8],
    metadata: &'static OperationMetadata,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
    check_content_type(&headers, ExpectedContentType::JsonLd, runtime.negotiation)?;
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
    enforce_security::<R>(
        runtime,
        metadata.security,
        guards.security_fn,
        metadata,
        None,
        None,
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
    let resource = R::from_write_bytes_for_operation(metadata.name, body)?;
    enforce_security(
        runtime,
        metadata.security_post_denormalize,
        guards.security_post_denormalize_fn,
        metadata,
        Some(&resource),
        None,
        user.as_ref(),
    )
    .await?;

    run_hook(
        runtime,
        HookStage::PreValidate,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let val_ctx = ValidationContext::new(metadata.validation_groups);
    resource
        .validate_resource(&val_ctx)
        .map_err(ApiError::validation)?;

    run_hook(
        runtime,
        HookStage::PreProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let ctx = ProcessContext::<R, R::UriVariables>::new(None, None, metadata, user.clone());
    let processed = processor.process_erased(resource, &ctx).await?;
    run_hook(
        runtime,
        HookStage::PostProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    if let Some(created) = processed {
        let iri = created.iri();
        let payload =
            serialize_secured_item(&created, metadata, user.as_ref(), None, runtime).await?;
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

pub(crate) async fn serialize_secured_item<R: ApiResource>(
    item: &R,
    metadata: &'static OperationMetadata,
    user: Option<&Principal>,
    sparse_fields: Option<&[String]>,
    runtime: &RuntimeConfig,
) -> Result<Value, ApiError> {
    let hidden = runtime
        .security
        .hidden_properties(R::METADATA, Some(item), user)
        .await;
    let options = runtime.serialize_options(
        metadata.name,
        sparse_fields,
        (!hidden.is_empty()).then_some(hidden.as_slice()),
    );
    serialize_item_with_options(item, &options)
}

fn make_item_write_handler<R: ApiResource>(
    op: OpContext<R>,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    is_patch: bool,
) -> impl Fn(HeaderMap, Path<String>, Bytes) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>, body: Bytes| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        let op = op.clone();
        Box::pin(async move {
            let link = op.runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_item_write(headers, &raw_id, &body, provider, processor, &op, is_patch)
                    .await,
                op.metadata,
                link.as_ref(),
                &op.runtime.api_prefix,
            )
        })
    }
}

async fn handle_item_write<R: ApiResource>(
    headers: HeaderMap,
    raw_id: &str,
    body: &[u8],
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    op: &OpContext<R>,
    is_patch: bool,
) -> Result<Response, ApiError> {
    let runtime = &op.runtime;
    let metadata = op.metadata;
    let guards = op.guards;
    check_accept(&headers, runtime.negotiation)?;
    let ct = if is_patch {
        ExpectedContentType::MergePatch
    } else {
        ExpectedContentType::JsonLd
    };
    check_content_type(&headers, ct, runtime.negotiation)?;
    let user = authenticate_request(&headers, runtime).await?;

    let (vars, mut current, previous) =
        load_item_for_write(raw_id, metadata, provider, user.as_ref(), runtime).await?;

    enforce_security(
        runtime,
        metadata.security,
        guards.security_fn,
        metadata,
        Some(&current),
        Some(&previous),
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
    if is_patch {
        current.apply_patch_bytes_for_operation(metadata.name, body)?;
    } else {
        current.apply_write_bytes_for_operation(metadata.name, body)?;
    }

    enforce_security(
        runtime,
        metadata.security_post_denormalize,
        guards.security_post_denormalize_fn,
        metadata,
        Some(&current),
        Some(&previous),
        user.as_ref(),
    )
    .await?;

    run_hook(
        runtime,
        HookStage::PreValidate,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let val_ctx = ValidationContext::new(metadata.validation_groups);
    current
        .validate_resource(&val_ctx)
        .map_err(ApiError::validation)?;

    run_hook(
        runtime,
        HookStage::PreProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;
    let ctx = ProcessContext::<R, R::UriVariables>::new(
        Some(vars),
        Some(previous),
        metadata,
        user.clone(),
    );
    let processed = processor.process_erased(current, &ctx).await?;
    run_hook(
        runtime,
        HookStage::PostProcess,
        R::METADATA,
        metadata,
        user.as_ref(),
        None,
    )
    .await?;

    encode_write_response(processed, metadata, user.as_ref(), runtime).await
}

async fn load_item_for_write<R: ApiResource>(
    raw_id: &str,
    metadata: &'static OperationMetadata,
    provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
    user: Option<&Principal>,
    runtime: &RuntimeConfig,
) -> Result<(R::UriVariables, R, R), ApiError> {
    run_hook(
        runtime,
        HookStage::PreRead,
        R::METADATA,
        metadata,
        user,
        None,
    )
    .await?;
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let item_ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, user.cloned());
    let current = provider.provide_erased(&item_ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let previous = current.clone();
    run_hook(
        runtime,
        HookStage::PostRead,
        R::METADATA,
        metadata,
        user,
        None,
    )
    .await?;
    Ok((vars, current, previous))
}

async fn encode_write_response<R: ApiResource>(
    processed: Option<R>,
    metadata: &'static OperationMetadata,
    user: Option<&Principal>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    if let Some(updated) = processed {
        let payload = serialize_secured_item(&updated, metadata, user, None, runtime).await?;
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
    guards: OperationGuards<R>,
    runtime: RuntimeConfig,
) -> impl Fn(HeaderMap, Path<String>) -> BoxHandlerFuture + Clone + Send + Sync + 'static {
    move |headers: HeaderMap, Path(raw_id): Path<String>| {
        let provider = Arc::clone(&provider);
        let processor = Arc::clone(&processor);
        let runtime = runtime.clone();
        Box::pin(async move {
            let link = runtime.hydra_link_header.clone();
            finish_operation_with_prefix(
                handle_delete(
                    headers, &raw_id, metadata, provider, processor, guards, &runtime,
                )
                .await,
                metadata,
                link.as_ref(),
                &runtime.api_prefix,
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
    guards: OperationGuards<R>,
    runtime: &RuntimeConfig,
) -> Result<Response, ApiError> {
    check_accept(&headers, runtime.negotiation)?;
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
    let vars = R::UriVariables::parse_single_segment(raw_id)?;
    let item_ctx = ItemContext::<R, R::UriVariables>::new(vars.clone(), metadata, user.clone());
    let current = provider.provide_erased(&item_ctx).await?.ok_or_else(|| {
        ApiError::not_found(format!(
            "{} `{raw_id}` was not found.",
            R::METADATA.short_name
        ))
    })?;
    let previous = current.clone();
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
        guards.security_fn,
        metadata,
        Some(&current),
        Some(&previous),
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
    let process_ctx =
        ProcessContext::<R, R::UriVariables>::new(Some(vars), Some(previous), metadata, user);
    let _ = processor.process_erased(current, &process_ctx).await?;
    run_hook(
        runtime,
        HookStage::PostProcess,
        R::METADATA,
        metadata,
        process_ctx.user(),
        None,
    )
    .await?;
    Ok(empty_response(metadata.status_code))
}

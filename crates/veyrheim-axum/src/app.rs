//! Application builder (`App`), fail-fast startup validation (`BuildError`), Hydra endpoints
//! (`/`, `/contexts/*`, `/docs.jsonld`), OpenAPI / JSON Schema endpoints, and router assembly.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use axum::Router;
use axum::routing::{MethodRouter, get};
use http::{HeaderMap, HeaderValue};
use serde_json::Value;
use thiserror::Error;
use veyrheim_core::{
    ApiResource, Authenticator, CacheHeadersConfig, ErasedAuthenticator, ErasedCollectionProvider,
    ErasedItemProvider, ErasedProcessor, HookRegistry, LifecycleHook, MissingBinding,
    ResolveOperations, ResourceMetadata, SecurityEvaluator, SecurityVoter, StateRegistry,
    StatusCode,
};
use veyrheim_jsonld::{
    ContextMode, HydraDocInfo, build_api_documentation,
    build_constraint_violation_context_document, build_entrypoint_at,
    build_entrypoint_context_document, build_error_context_document, build_hydra_link_header,
    build_resource_context_document, join_prefix, normalize_prefix,
};

use crate::decorate::DecoratorRegistry;
use crate::handlers::{RuntimeConfig, mount_resource_operations};
use crate::negotiation::{NegotiationConfig, check_accept};
use crate::response::{finish_with_prefix, jsonld_bytes_response};

struct GlobalProcessorHooks {
    #[cfg(feature = "cache")]
    cache_purger: Option<Arc<dyn veyrheim_cache::ErasedCachePurger>>,
    #[cfg(feature = "mercure")]
    mercure_publisher: Option<Arc<dyn veyrheim_mercure::ErasedMercurePublisher>>,
    #[cfg(feature = "mercure")]
    mercure_base_url: Option<String>,
}

type ResourceBinder = Box<
    dyn FnOnce(
        &StateRegistry,
        &DecoratorRegistry,
        &GlobalProcessorHooks,
        &RuntimeConfig,
        &mut BTreeMap<String, MethodRouter>,
    ) -> Result<(), Vec<MissingBinding>>,
>;

/// Error returned by [`App::build`] when startup validation fails.
#[derive(Debug, Error)]
pub enum BuildError {
    /// One or more declared resource operations reference providers or processors that were not
    /// registered on [`App`].
    MissingBindings(Vec<MissingBinding>),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBindings(bindings) => {
                writeln!(
                    f,
                    "Veyrheim App::build() failed: {} missing provider/processor registration(s):",
                    bindings.len()
                )?;
                for binding in bindings {
                    writeln!(f, "  - {binding}")?;
                }
                Ok(())
            }
        }
    }
}

/// Builder for assembling a Veyrheim JSON-LD / Hydra application on Axum.
///
/// Register concrete state providers and processors with [`App::provider`] / [`App::processor`],
/// register resources with [`App::resource`], optionally enable OpenAPI / Swagger UI / ReDoc /
/// Scalar docs, and call [`App::build`] to validate every binding at startup.
///
/// Every built application automatically serves:
/// - `GET /` — Hydra Entrypoint (configurable via [`App::entrypoint_path`] /
///   [`App::disable_entrypoint`])
/// - `GET /contexts/{ShortName}`, `/contexts/Entrypoint`, `/contexts/Error`,
///   `/contexts/ConstraintViolation` — standalone JSON-LD `@context` documents
/// - `GET /docs.jsonld` — Hydra `hydra:ApiDocumentation` (plus RFC 8288 `Link` headers on API
///   responses)
///
/// # Examples
///
/// ```
/// use veyrheim_axum::App;
///
/// let built = App::new().build().unwrap();
/// let _router = built.into_router();
/// ```
pub struct App {
    registry: StateRegistry,
    resources: Vec<&'static ResourceMetadata>,
    binders: Vec<ResourceBinder>,
    decorators: DecoratorRegistry,
    authenticator: Option<Arc<dyn ErasedAuthenticator>>,
    security: SecurityEvaluator,
    hooks: HookRegistry,
    negotiation: NegotiationConfig,
    context_mode: ContextMode,
    api_prefix: String,
    default_cache_headers: Option<CacheHeadersConfig>,
    #[cfg(feature = "cache")]
    cache_purger: Option<Arc<dyn veyrheim_cache::ErasedCachePurger>>,
    #[cfg(feature = "mercure")]
    mercure_hub_url: Option<String>,
    #[cfg(feature = "mercure")]
    mercure_base_url: Option<String>,
    #[cfg(feature = "mercure")]
    mercure_publisher: Option<Arc<dyn veyrheim_mercure::ErasedMercurePublisher>>,
    entrypoint_path: Option<String>,
    entrypoint_disabled: bool,
    hydra_docs_path: Option<String>,
    hydra_docs_info: Option<HydraDocInfo>,
    #[cfg(feature = "openapi")]
    docs_path: Option<String>,
    #[cfg(feature = "redoc")]
    redoc_path: Option<String>,
    #[cfg(feature = "scalar")]
    scalar_path: Option<String>,
    #[cfg(feature = "openapi")]
    openapi_info: veyrheim_openapi::OpenApiInfo,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// Creates a new, empty [`App`] builder.
    pub fn new() -> Self {
        Self {
            registry: StateRegistry::new(),
            resources: Vec::new(),
            binders: Vec::new(),
            decorators: DecoratorRegistry::new(),
            authenticator: None,
            security: SecurityEvaluator::new(),
            hooks: HookRegistry::new(),
            negotiation: NegotiationConfig::default(),
            context_mode: ContextMode::default(),
            api_prefix: String::new(),
            default_cache_headers: None,
            #[cfg(feature = "cache")]
            cache_purger: None,
            #[cfg(feature = "mercure")]
            mercure_hub_url: None,
            #[cfg(feature = "mercure")]
            mercure_base_url: None,
            #[cfg(feature = "mercure")]
            mercure_publisher: None,
            entrypoint_path: None,
            entrypoint_disabled: false,
            hydra_docs_path: None,
            hydra_docs_info: None,
            #[cfg(feature = "openapi")]
            docs_path: None,
            #[cfg(feature = "redoc")]
            redoc_path: None,
            #[cfg(feature = "scalar")]
            scalar_path: None,
            #[cfg(feature = "openapi")]
            openapi_info: veyrheim_openapi::OpenApiInfo::default(),
        }
    }

    /// Registers a pluggable [`Authenticator`] extracting an optional [`veyrheim_core::Principal`]
    /// from incoming HTTP headers.
    #[must_use]
    pub fn authenticator<A: Authenticator>(mut self, authenticator: A) -> Self {
        self.authenticator = Some(Arc::new(authenticator));
        self
    }

    /// Registers a custom [`SecurityVoter`] consulted by `is_granted('ATTR')` security rules.
    #[must_use]
    pub fn voter<V: SecurityVoter>(mut self, voter: V) -> Self {
        self.security.add_voter(voter);
        self
    }

    /// Registers a [`LifecycleHook`] invoked across pipeline stages (`PreRead` .. `PostProcess`).
    #[must_use]
    pub fn hook<H: LifecycleHook>(mut self, hook: H) -> Self {
        self.hooks.push(hook);
        self
    }

    /// Decorates every resolved [`veyrheim_core::ItemProvider`] for resource `R` at startup
    /// without modifying `R`'s `#[derive(ApiResource)]` declaration.
    #[must_use]
    pub fn decorate_item_provider<R, F>(mut self, decorator: F) -> Self
    where
        R: ApiResource,
        F: Fn(
                Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
            ) -> Arc<dyn ErasedItemProvider<R, R::UriVariables>>
            + Send
            + Sync
            + 'static,
    {
        self.decorators.add_item_provider::<R, F>(decorator);
        self
    }

    /// Decorates every resolved [`veyrheim_core::CollectionProvider`] for resource `R` at startup
    /// without modifying `R`'s `#[derive(ApiResource)]` declaration.
    #[must_use]
    pub fn decorate_collection_provider<R, F>(mut self, decorator: F) -> Self
    where
        R: ApiResource,
        F: Fn(Arc<dyn ErasedCollectionProvider<R, ()>>) -> Arc<dyn ErasedCollectionProvider<R, ()>>
            + Send
            + Sync
            + 'static,
    {
        self.decorators.add_collection_provider::<R, F>(decorator);
        self
    }

    /// Decorates every resolved [`veyrheim_core::Processor`] for resource `R` at startup without
    /// modifying `R`'s `#[derive(ApiResource)]` declaration.
    #[must_use]
    pub fn decorate_processor<R, F>(mut self, decorator: F) -> Self
    where
        R: ApiResource,
        F: Fn(
                Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
            ) -> Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>
            + Send
            + Sync
            + 'static,
    {
        self.decorators.add_processor::<R, F>(decorator);
        self
    }

    /// Registers a shared application dependency (such as a database connection pool or HTTP
    /// client) injected once at [`App::build`] into providers and processors declared with
    /// `#[veyrheim::provider(...)]` / `#[veyrheim::processor(...)]`.
    #[must_use]
    pub fn state<S: Send + Sync + 'static>(mut self, state: S) -> Self {
        self.registry.insert_state(state);
        self
    }

    /// Registers a concrete state provider instance (implementing `ItemProvider` and/or
    /// `CollectionProvider`). Takes precedence over `#[provider(...)]` startup injection when both
    /// are present.
    #[must_use]
    pub fn provider<P: Send + Sync + 'static>(mut self, provider: P) -> Self {
        self.registry.insert(provider);
        self
    }

    /// Registers a concrete state processor instance (implementing `Processor`). Takes precedence
    /// over `#[processor(...)]` startup injection when both are present.
    #[must_use]
    pub fn processor<Pr: Send + Sync + 'static>(mut self, processor: Pr) -> Self {
        self.registry.insert(processor);
        self
    }

    /// Registers an [`veyrheim_core::ApiResource`] type and queues its operations for resolution
    /// at [`App::build`].
    ///
    /// Duplicate registrations of the same resource type are ignored cleanly so combining explicit
    /// `.resource::<R>()` calls with [`App::discover_resources`] never produces duplicate routes.
    #[must_use]
    pub fn resource<R: ResolveOperations>(mut self) -> Self {
        if self
            .resources
            .iter()
            .any(|existing| existing.rust_type_name == R::METADATA.rust_type_name)
        {
            return self;
        }
        self.resources.push(R::METADATA);
        self.binders.push(Box::new(
            |registry, decorators, global_hooks, runtime, routes| {
                let mut resolved = R::resolve_operations(registry)?;
                decorators.apply(&mut resolved);
                apply_global_processor_hooks(&mut resolved, global_hooks, runtime);
                mount_resource_operations(resolved, runtime, routes);
                Ok(())
            },
        ));
        self
    }

    /// Registers every `#[derive(ApiResource)]` resource submitted via `inventory` when the
    /// `auto-discovery` feature is enabled.
    ///
    /// Explicit `.resource::<R>()` calls remain the default; calling `discover_resources()` opts
    /// into automatic registration of all linked resources (deduplicating any already registered).
    #[cfg(feature = "auto-discovery")]
    #[must_use]
    pub fn discover_resources(mut self) -> Self {
        let mut entries: Vec<&'static DiscoveredResource> =
            inventory::iter::<DiscoveredResource>().collect();
        entries.sort_by_key(|entry| entry.short_name);
        for entry in entries {
            self = (entry.register)(self);
        }
        self
    }

    /// Enables or disables the `application/json` compatibility media-type alias (ADR 0002).
    ///
    /// Defaults to `false` (strict `application/ld+json` only). Even when enabled, responses are
    /// always JSON-LD / Hydra and `PATCH` still requires `application/merge-patch+json`.
    #[must_use]
    pub const fn allow_json_media_type_alias(mut self, allow: bool) -> Self {
        self.negotiation.allow_json_media_type_alias = allow;
        self
    }

    /// Configures how JSON-LD `@context` values are emitted (`External` or `Inline`).
    #[must_use]
    pub const fn jsonld_context_mode(mut self, mode: ContextMode) -> Self {
        self.context_mode = mode;
        self
    }

    /// Sets global default HTTP cache headers (`ETag`, `Cache-Control`, `Vary`, `Cache-Tags`)
    /// applied to `GET` operations unless overridden on a resource or operation via `#[api(cache)]`.
    #[cfg(feature = "cache")]
    #[must_use]
    pub const fn default_cache_headers(mut self, config: CacheHeadersConfig) -> Self {
        self.default_cache_headers = Some(config);
        self
    }

    /// Registers a [`veyrheim_cache::CachePurger`] (such as `VarnishBanPurger` or
    /// `InMemoryCachePurger`) to invalidate canonical resource & collection IRIs automatically
    /// after every write or delete operation.
    #[cfg(feature = "cache")]
    #[must_use]
    pub fn cache_purger<P: veyrheim_cache::CachePurger>(mut self, purger: P) -> Self {
        self.cache_purger = Some(Arc::new(purger));
        self
    }

    /// Enables Mercure hub discovery (`Link: <hub_url>; rel="mercure"`) and automatic real-time
    /// JSON-LD publishing for every resource declared with `#[api(mercure)]`.
    #[cfg(feature = "mercure")]
    #[must_use]
    pub fn mercure<P: veyrheim_mercure::MercurePublisher>(
        mut self,
        hub_url: impl Into<String>,
        publisher: P,
    ) -> Self {
        self.mercure_hub_url = Some(hub_url.into());
        self.mercure_publisher = Some(Arc::new(publisher));
        self
    }

    /// Configures an absolute origin prepended to relative resource IRIs when publishing Mercure
    /// topics (for example `"https://api.example.com"`).
    #[cfg(feature = "mercure")]
    #[must_use]
    pub fn mercure_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.mercure_base_url = Some(base_url.into());
        self
    }

    /// Configures a route prefix (for example `"/api"`) applied to all framework-managed API
    /// endpoints: Hydra Entrypoint (`GET /api`), standalone `@context` documents
    /// (`/api/contexts/*`), Hydra API documentation (`/api/docs.jsonld` + `Link` header),
    /// OpenAPI & documentation UIs (`/api/docs`, `/api/docs.json`, `/api/redoc`, `/api/scalar`),
    /// JSON Schemas (`/api/schemas/*.json`), and JSON-LD `@context` references in responses.
    ///
    /// Freeing `"/"` lets you mount a web landing page or frontend shell alongside the API.
    /// Resource `#[api(path = "/api/...")]` declarations should include the same prefix so
    /// compile-time `Iri<T>` parsing and serialization match the mounted routes.
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.api_prefix = normalize_prefix(&prefix.into());
        self
    }

    /// Overrides the HTTP path where the Hydra Entrypoint is served (defaults to `"/"`, or the
    /// configured [`App::prefix`] when set).
    #[must_use]
    pub fn entrypoint_path(mut self, path: impl Into<String>) -> Self {
        self.entrypoint_path = Some(path.into());
        self.entrypoint_disabled = false;
        self
    }

    /// Disables automatic mounting of the Hydra Entrypoint route.
    #[must_use]
    pub fn disable_entrypoint(mut self) -> Self {
        self.entrypoint_path = None;
        self.entrypoint_disabled = true;
        self
    }

    /// Overrides the HTTP path where `hydra:ApiDocumentation` is served (defaults to
    /// `"{docs_path}.jsonld"` when [`App::docs`] is configured, or `"/docs.jsonld"` otherwise).
    #[must_use]
    pub fn hydra_docs_path(mut self, path: impl Into<String>) -> Self {
        self.hydra_docs_path = Some(path.into());
        self
    }

    /// Customizes the metadata embedded in the generated `hydra:ApiDocumentation` document.
    #[must_use]
    pub fn hydra_docs_info(mut self, info: HydraDocInfo) -> Self {
        self.hydra_docs_info = Some(info);
        self
    }

    /// Sets the OpenAPI 3.1 `info` metadata (title, version, description, security schemes).
    #[cfg(feature = "openapi")]
    #[must_use]
    pub fn openapi_info(mut self, info: veyrheim_openapi::OpenApiInfo) -> Self {
        self.openapi_info = info;
        self
    }

    /// Enables OpenAPI 3.1 documentation at `{path}.json` (for example `/docs.json`) and, when the
    /// `swagger-ui` feature is enabled, serves Swagger UI at `{path}` (for example `/docs`).
    #[cfg(feature = "openapi")]
    #[must_use]
    pub fn docs(mut self, path: impl Into<String>) -> Self {
        self.docs_path = Some(path.into());
        self
    }

    /// Mounts the ReDoc interactive documentation UI at `path` (for example `"/redoc"`).
    #[cfg(feature = "redoc")]
    #[must_use]
    pub fn redoc(mut self, path: impl Into<String>) -> Self {
        self.redoc_path = Some(path.into());
        self
    }

    /// Mounts the Scalar interactive documentation UI at `path` (for example `"/scalar"`).
    #[cfg(feature = "scalar")]
    #[must_use]
    pub fn scalar(mut self, path: impl Into<String>) -> Self {
        self.scalar_path = Some(path.into());
        self
    }

    /// Validates all provider/processor registrations across every registered resource, freezes
    /// resolved `Arc` handles into Axum route handlers, and builds the application.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::MissingBindings`] listing **every** unregistered provider or
    /// processor referenced by any operation.
    pub fn build(mut self) -> Result<BuiltApp, BuildError> {
        let resolved_entrypoint = self.resolve_entrypoint_path();
        let hydra_docs_path = self.resolve_hydra_docs_path();
        let hydra_doc_info =
            self.resolve_hydra_doc_info(&hydra_docs_path, resolved_entrypoint.as_deref());
        let hydra_link_header =
            HeaderValue::from_str(&build_hydra_link_header(&hydra_docs_path)).ok();
        #[cfg(feature = "mercure")]
        let mercure_link_header = self.mercure_hub_url.as_deref().and_then(|url| {
            HeaderValue::from_str(&veyrheim_mercure::build_mercure_link_header(url)).ok()
        });
        #[cfg(not(feature = "mercure"))]
        let mercure_link_header = None;

        let runtime = RuntimeConfig {
            negotiation: self.negotiation,
            context_mode: self.context_mode,
            api_prefix: Arc::from(self.api_prefix.as_str()),
            hydra_docs_path: Arc::from(hydra_docs_path.as_str()),
            hydra_link_header,
            mercure_link_header,
            default_cache_headers: self.default_cache_headers,
            authenticator: self.authenticator.clone(),
            security: self.security.clone(),
            hooks: self.hooks.clone(),
        };

        let global_hooks = GlobalProcessorHooks {
            #[cfg(feature = "cache")]
            cache_purger: self.cache_purger.clone(),
            #[cfg(feature = "mercure")]
            mercure_publisher: self.mercure_publisher.clone(),
            #[cfg(feature = "mercure")]
            mercure_base_url: self.mercure_base_url.clone(),
        };

        let mut route_table: BTreeMap<String, MethodRouter> = BTreeMap::new();
        let mut missing: Vec<MissingBinding> = Vec::new();

        for binder in std::mem::take(&mut self.binders) {
            if let Err(mut errs) = binder(
                &self.registry,
                &self.decorators,
                &global_hooks,
                &runtime,
                &mut route_table,
            ) {
                missing.append(&mut errs);
            }
        }

        if !missing.is_empty() {
            return Err(BuildError::MissingBindings(missing));
        }

        let hydra_docs = build_api_documentation(&hydra_doc_info, &self.resources);

        let mut router = Router::new();
        let occupied_paths: Vec<String> = route_table.keys().cloned().collect();
        for (path, method_router) in route_table {
            router = router.route(&path, method_router);
        }

        router = mount_hydra_routes(
            router,
            &self.resources,
            &self.api_prefix,
            resolved_entrypoint.as_deref(),
            &hydra_docs_path,
            &hydra_docs,
            &occupied_paths,
            &runtime,
        );

        #[cfg(feature = "openapi")]
        let openapi = {
            let (updated_router, spec) =
                self.mount_openapi_and_schemas(router, resolved_entrypoint.as_deref(), &runtime);
            router = updated_router;
            spec
        };

        Ok(BuiltApp {
            router,
            resources: self.resources,
            hydra_docs,
            #[cfg(feature = "openapi")]
            openapi,
        })
    }

    fn resolve_entrypoint_path(&self) -> Option<String> {
        if self.entrypoint_disabled {
            return None;
        }
        Some(match &self.entrypoint_path {
            Some(explicit) => join_prefix(&self.api_prefix, explicit),
            None => join_prefix(&self.api_prefix, "/"),
        })
    }

    fn resolve_hydra_docs_path(&self) -> String {
        if let Some(explicit) = &self.hydra_docs_path {
            return join_prefix(&self.api_prefix, explicit);
        }
        #[cfg(feature = "openapi")]
        if let Some(docs_path) = &self.docs_path {
            let prefixed = join_prefix(&self.api_prefix, docs_path);
            let trimmed = prefixed.trim_end_matches('/');
            let base = if trimmed.is_empty() {
                join_prefix(&self.api_prefix, "/docs")
            } else {
                trimmed.to_owned()
            };
            return format!("{base}.jsonld");
        }
        join_prefix(&self.api_prefix, "/docs.jsonld")
    }

    fn resolve_hydra_doc_info(
        &self,
        hydra_docs_path: &str,
        entrypoint_path: Option<&str>,
    ) -> HydraDocInfo {
        if let Some(explicit) = &self.hydra_docs_info {
            return explicit.clone();
        }
        let entrypoint =
            entrypoint_path.map_or_else(|| join_prefix(&self.api_prefix, "/"), ToOwned::to_owned);

        #[cfg(feature = "openapi")]
        {
            let mut info = HydraDocInfo::new(self.openapi_info.title.clone(), hydra_docs_path);
            info.description.clone_from(&self.openapi_info.description);
            info.entrypoint_path = entrypoint;
            info
        }

        #[cfg(not(feature = "openapi"))]
        {
            let mut info = HydraDocInfo::new("Veyrheim API", hydra_docs_path);
            info.entrypoint_path = entrypoint;
            info
        }
    }

    #[cfg(feature = "openapi")]
    fn mount_openapi_and_schemas(
        &self,
        mut router: Router,
        entrypoint_path: Option<&str>,
        runtime: &RuntimeConfig,
    ) -> (Router, Option<veyrheim_openapi::utoipa::openapi::OpenApi>) {
        router = mount_json_schema_routes(router, &self.resources, &self.api_prefix, runtime);

        let needs_spec = self.docs_path.is_some() || self.has_redoc() || self.has_scalar();

        if !needs_spec {
            return (router, None);
        }

        let mut openapi_info = self.openapi_info.clone();
        if openapi_info.api_prefix.is_empty() && !self.api_prefix.is_empty() {
            openapi_info = openapi_info.with_api_prefix(&self.api_prefix);
        }
        if let Some(entry) = entrypoint_path {
            openapi_info = openapi_info.with_entrypoint_path(entry);
        }

        let spec = veyrheim_openapi::build_openapi(&openapi_info, &self.resources);

        if let Some(docs_path) = &self.docs_path {
            let prefixed = join_prefix(&self.api_prefix, docs_path);
            let trimmed = prefixed.trim_end_matches('/');
            let ui_path = if trimmed.is_empty() {
                join_prefix(&self.api_prefix, "/docs")
            } else {
                trimmed.to_owned()
            };
            let spec_path = format!("{ui_path}.json");
            router = mount_openapi_routes(router, &ui_path, &spec_path, &spec);
        }

        #[cfg(feature = "redoc")]
        if let Some(redoc_path) = &self.redoc_path {
            use utoipa_redoc::{Redoc, Servable};
            let path = join_prefix(&self.api_prefix, redoc_path);
            router = router.merge(Redoc::with_url(path, spec.clone()).custom_html(REDOC_ESM_HTML));
        }

        #[cfg(feature = "scalar")]
        if let Some(scalar_path) = &self.scalar_path {
            use utoipa_scalar::{Scalar, Servable};
            let path = join_prefix(&self.api_prefix, scalar_path);
            router = router.merge(Scalar::with_url(path, spec.clone()));
        }

        (router, Some(spec))
    }

    #[cfg(feature = "openapi")]
    fn has_redoc(&self) -> bool {
        #[cfg(feature = "redoc")]
        {
            self.redoc_path.is_some()
        }
        #[cfg(not(feature = "redoc"))]
        {
            let _ = self;
            false
        }
    }

    #[cfg(feature = "openapi")]
    fn has_scalar(&self) -> bool {
        #[cfg(feature = "scalar")]
        {
            self.scalar_path.is_some()
        }
        #[cfg(not(feature = "scalar"))]
        {
            let _ = self;
            false
        }
    }
}

fn apply_global_processor_hooks<R: ApiResource>(
    resolved: &mut veyrheim_core::ResolvedResourceOperations<R>,
    hooks: &GlobalProcessorHooks,
    runtime: &RuntimeConfig,
) {
    #[cfg(not(any(feature = "cache", feature = "mercure")))]
    let _ = (resolved, hooks, runtime);

    #[cfg(any(feature = "cache", feature = "mercure"))]
    for op in &mut resolved.operations {
        let (veyrheim_core::ResolvedOperation::Post {
            processor: processor_slot,
            ..
        }
        | veyrheim_core::ResolvedOperation::Put {
            processor: processor_slot,
            ..
        }
        | veyrheim_core::ResolvedOperation::Patch {
            processor: processor_slot,
            ..
        }
        | veyrheim_core::ResolvedOperation::Delete {
            processor: processor_slot,
            ..
        }) = op
        else {
            continue;
        };

        #[cfg(feature = "cache")]
        if let Some(purger) = &hooks.cache_purger {
            let inner = Arc::clone(processor_slot);
            *processor_slot = Arc::new(veyrheim_cache::ErasedInvalidatingDecorator::new(
                inner,
                Arc::clone(purger),
                false,
            ));
        }

        #[cfg(feature = "mercure")]
        if let Some(meta) = R::METADATA.mercure
            && let Some(publisher) = &hooks.mercure_publisher
        {
            let mut options = veyrheim_mercure::MercureOptions::from_metadata(meta);
            options.base_url.clone_from(&hooks.mercure_base_url);
            options.context_mode = runtime.context_mode;
            options.api_prefix = runtime.api_prefix.to_string();
            options.docs_jsonld_path = Some(runtime.hydra_docs_path.to_string());
            let inner = Arc::clone(processor_slot);
            *processor_slot = Arc::new(veyrheim_mercure::ErasedMercureDecorator::new(
                inner,
                Arc::clone(publisher),
                options,
            ));
        }

        #[cfg(not(feature = "mercure"))]
        let _ = runtime;
    }
}

#[allow(clippy::too_many_arguments)]
fn mount_hydra_routes(
    mut router: Router,
    resources: &[&'static ResourceMetadata],
    api_prefix: &str,
    entrypoint_path: Option<&str>,
    hydra_docs_path: &str,
    hydra_docs: &Value,
    occupied_paths: &[String],
    runtime: &RuntimeConfig,
) -> Router {
    let entrypoint_ctx = join_prefix(api_prefix, "/contexts/Entrypoint");
    if let Some(entry_path) = entrypoint_path
        && !occupied_paths.iter().any(|p| p == entry_path)
    {
        let doc = build_entrypoint_at(resources, entry_path, &entrypoint_ctx);
        router = mount_static_jsonld(router, entry_path, &doc, runtime);
    }

    router = mount_static_jsonld(
        router,
        &entrypoint_ctx,
        &build_entrypoint_context_document(resources, hydra_docs_path),
        runtime,
    );
    router = mount_static_jsonld(
        router,
        &join_prefix(api_prefix, "/contexts/Error"),
        &build_error_context_document(hydra_docs_path),
        runtime,
    );
    router = mount_static_jsonld(
        router,
        &join_prefix(api_prefix, "/contexts/ConstraintViolation"),
        &build_constraint_violation_context_document(hydra_docs_path),
        runtime,
    );

    for resource in resources {
        let path = join_prefix(api_prefix, &format!("/contexts/{}", resource.short_name));
        let doc = build_resource_context_document(resource, hydra_docs_path);
        router = mount_static_jsonld(router, &path, &doc, runtime);
    }

    if !occupied_paths.iter().any(|p| p == hydra_docs_path) {
        router = mount_static_jsonld(router, hydra_docs_path, hydra_docs, runtime);
    }

    router
}

fn mount_static_jsonld(router: Router, path: &str, doc: &Value, runtime: &RuntimeConfig) -> Router {
    let bytes: Arc<[u8]> = Arc::from(serde_json::to_vec(doc).unwrap_or_else(|_| b"{}".to_vec()));
    let negotiation = runtime.negotiation;
    let link_header = runtime.hydra_link_header.clone();
    let api_prefix = Arc::clone(&runtime.api_prefix);

    router.route(
        path,
        get(move |headers: HeaderMap| {
            let bytes = Arc::clone(&bytes);
            let link_header = link_header.clone();
            let api_prefix = Arc::clone(&api_prefix);
            async move {
                let res = check_accept(&headers, negotiation)
                    .map(|()| jsonld_bytes_response(StatusCode::OK, bytes.to_vec()));
                finish_with_prefix(res, link_header.as_ref(), &api_prefix)
            }
        }),
    )
}

#[cfg(feature = "openapi")]
fn mount_json_schema_routes(
    mut router: Router,
    resources: &[&'static ResourceMetadata],
    api_prefix: &str,
    runtime: &RuntimeConfig,
) -> Router {
    use veyrheim_openapi::{
        SchemaTarget, build_constraint_violation_json_schema_with_prefix,
        build_hydra_error_json_schema_with_prefix, build_resource_json_schema_with_prefix,
    };

    for resource in resources {
        let path = join_prefix(
            api_prefix,
            &format!("/schemas/{}.json", resource.short_name),
        );
        let doc = build_resource_json_schema_with_prefix(resource, SchemaTarget::Item, api_prefix);
        router = mount_static_schema_json(router, &path, &doc, runtime);
    }

    router = mount_static_schema_json(
        router,
        &join_prefix(api_prefix, "/schemas/HydraError.json"),
        &build_hydra_error_json_schema_with_prefix(api_prefix),
        runtime,
    );
    router = mount_static_schema_json(
        router,
        &join_prefix(api_prefix, "/schemas/ConstraintViolation.json"),
        &build_constraint_violation_json_schema_with_prefix(api_prefix),
        runtime,
    );

    router
}

#[cfg(feature = "openapi")]
fn mount_static_schema_json(
    router: Router,
    path: &str,
    doc: &Value,
    runtime: &RuntimeConfig,
) -> Router {
    use axum::response::IntoResponse;

    use crate::response::apply_hydra_link_header;

    let bytes: Arc<[u8]> = Arc::from(serde_json::to_vec(doc).unwrap_or_else(|_| b"{}".to_vec()));
    let link_header = runtime.hydra_link_header.clone();

    router.route(
        path,
        get(move || {
            let bytes = Arc::clone(&bytes);
            let link_header = link_header.clone();
            async move {
                let mut resp = (
                    [(
                        http::header::CONTENT_TYPE,
                        "application/schema+json; charset=utf-8",
                    )],
                    bytes.to_vec(),
                )
                    .into_response();
                apply_hydra_link_header(&mut resp, link_header.as_ref());
                resp
            }
        }),
    )
}

#[cfg(feature = "redoc")]
const REDOC_ESM_HTML: &str = r#"<!DOCTYPE html>
<html>
  <head>
    <title>ReDoc</title>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <style>
      body {
        margin: 0;
        padding: 0;
      }
    </style>
  </head>
  <body>
    <div id="redoc-container"></div>
    <script type="module">
      import * as RedocModule from "https://cdn.redoc.ly/redoc/latest/bundles/redoc.standalone.js";
      const init = RedocModule.init ?? RedocModule.default?.init ?? window.Redoc?.init;
      init($spec, $config, document.getElementById("redoc-container"));
    </script>
  </body>
</html>
"#;

#[cfg(feature = "openapi")]
fn mount_openapi_routes(
    router: Router,
    ui_path: &str,
    spec_path: &str,
    spec: &veyrheim_openapi::utoipa::openapi::OpenApi,
) -> Router {
    #[cfg(feature = "swagger-ui")]
    {
        // `SwaggerUi::url` serves BOTH the OpenAPI JSON at `spec_path` AND Swagger UI at `ui_path`.
        router.merge(
            utoipa_swagger_ui::SwaggerUi::new(ui_path.to_owned())
                .url(spec_path.to_owned(), spec.clone()),
        )
    }

    #[cfg(not(feature = "swagger-ui"))]
    {
        let _ = ui_path;
        let json_bytes = serde_json::to_vec(spec).unwrap_or_else(|_| b"{}".to_vec());
        router.route(
            spec_path,
            get(move || {
                let bytes = json_bytes.clone();
                async move { ([(http::header::CONTENT_TYPE, "application/json")], bytes) }
            }),
        )
    }
}

/// Registration handle submitted via `inventory` when the `auto-discovery` feature is enabled.
#[cfg(feature = "auto-discovery")]
#[derive(Debug, Clone, Copy)]
pub struct DiscoveredResource {
    /// Short resource name used for deterministic ordering.
    pub short_name: &'static str,
    /// Callback registering the concrete resource type onto [`App`].
    pub register: fn(App) -> App,
}

#[cfg(feature = "auto-discovery")]
inventory::collect!(DiscoveredResource);

/// Validated, ready-to-serve Veyrheim application.
pub struct BuiltApp {
    router: Router,
    resources: Vec<&'static ResourceMetadata>,
    hydra_docs: Value,
    #[cfg(feature = "openapi")]
    openapi: Option<veyrheim_openapi::utoipa::openapi::OpenApi>,
}

impl BuiltApp {
    /// Consumes this [`BuiltApp`] and returns the configured [`axum::Router`].
    pub fn into_router(self) -> Router {
        self.router
    }

    /// Returns static metadata for all resources registered on this application.
    pub fn resources(&self) -> &[&'static ResourceMetadata] {
        &self.resources
    }

    /// Returns the generated `hydra:ApiDocumentation` JSON-LD document.
    pub const fn hydra_docs(&self) -> &Value {
        &self.hydra_docs
    }

    /// Returns the generated OpenAPI 3.1 specification if OpenAPI docs/UIs were configured.
    #[cfg(feature = "openapi")]
    pub const fn openapi(&self) -> Option<&veyrheim_openapi::utoipa::openapi::OpenApi> {
        self.openapi.as_ref()
    }

    /// Builds a standalone JSON Schema Draft 2020-12 document for the registered resource named
    /// `short_name` and representation `target`.
    #[cfg(feature = "openapi")]
    pub fn json_schema(
        &self,
        short_name: &str,
        target: veyrheim_openapi::SchemaTarget,
    ) -> Option<Value> {
        self.resources
            .iter()
            .find(|r| r.short_name == short_name)
            .map(|meta| veyrheim_openapi::build_resource_json_schema(meta, target))
    }
}

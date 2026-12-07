//! Application builder (`App`), fail-fast startup validation (`BuildError`), and router assembly.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use axum::response::Redirect;
use axum::routing::{MethodRouter, get};
use axum::{Json, Router};
use http::HeaderValue;
use serde_json::{Value, json};
use thiserror::Error;

#[cfg(feature = "openapi")]
use crate::core::OperationDtoSchemas;
use crate::core::{
    ApiResource, Authenticator, CacheHeadersConfig, ErasedAuthenticator, ErasedCollectionProvider,
    ErasedItemProvider, ErasedProcessor, HookRegistry, LifecycleHook, MissingBinding,
    ResolveOperations, ResourceMetadata, SecurityEvaluator, SecurityVoter, StateRegistry,
};
#[cfg(feature = "auto-discovery")]
use crate::core::{ErasedLifecycleHook, ErasedSecurityVoter};
use crate::http::cli_hook::AppIntrospection;
use crate::http::decorate::DecoratorRegistry;
use crate::http::docs::{mount_hydra_routes, mount_json_schema_routes};
use crate::http::handlers::{RuntimeConfig, mount_resource_operations};
use crate::http::negotiation::NegotiationConfig;
use crate::jsonld::{
    ContextMode, HydraDocInfo, build_api_documentation, build_hydra_link_header, join_prefix,
    normalize_prefix,
};
use crate::schema::{SchemaTarget, build_resource_json_schema};

type ResourceBinder = Box<
    dyn FnOnce(
        &StateRegistry,
        &DecoratorRegistry,
        &RuntimeConfig,
        &mut BTreeMap<String, MethodRouter>,
    ) -> Result<(), Vec<MissingBinding>>,
>;

#[cfg(feature = "openapi")]
type OpenApiCustomizer = Box<dyn FnOnce(&mut crate::openapi::utoipa::openapi::OpenApi)>;

/// Configuration for the built-in JSON health-check endpoint (`GET /health`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthRouteConfig {
    /// HTTP route path (defaults to `"/health"`).
    pub path: String,
    /// Service name returned in the JSON payload.
    pub service: String,
    /// Service version returned in the JSON payload.
    pub version: String,
    /// OpenAPI tag assigned to the documented health endpoint.
    pub tag: String,
}

impl HealthRouteConfig {
    /// Creates a [`HealthRouteConfig`] serving `GET /health` with `service` and `version`.
    pub fn new(service: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            path: "/health".to_owned(),
            service: service.into(),
            version: version.into(),
            tag: "Operations".to_owned(),
        }
    }
}

/// Error returned by [`App::build`] when startup validation fails.
#[derive(Debug, Error)]
pub enum BuildError {
    /// One or more declared resource operations reference providers or processors that were not
    /// registered on [`App`].
    MissingBindings(Vec<MissingBinding>),
    /// An auto-discovered authenticator, security voter, or lifecycle hook requires shared state
    /// that was not registered via [`App::state`].
    MissingServiceState {
        /// Service role (`"Authenticator"`, `"SecurityVoter"`, or `"LifecycleHook"`).
        role: &'static str,
        /// Concrete Rust type name of the discovered service.
        type_name: &'static str,
        /// Missing shared state type name.
        missing_state: &'static str,
    },
    /// Multiple `#[authenticator]` implementations were discovered with no explicit
    /// [`App::authenticator`] override.
    MultipleAuthenticators(Vec<&'static str>),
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
            Self::MissingServiceState {
                role,
                type_name,
                missing_state,
            } => write!(
                f,
                "Veyrheim App::build() failed: auto-discovered {role} `{type_name}` requires shared state `{missing_state}` — register it with `.state(...)`"
            ),
            Self::MultipleAuthenticators(types) => write!(
                f,
                "Veyrheim App::build() failed: multiple auto-discovered authenticators found ({}); register the intended one explicitly with `.authenticator(...)`",
                types.join(", ")
            ),
        }
    }
}

/// Builder for assembling a Veyrheim JSON-LD / Hydra HTTP application.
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
/// - `GET /schemas/{ShortName}.json`, `/schemas/HydraError.json`,
///   `/schemas/ConstraintViolation.json` — JSON Schema Draft 2020-12 documents
///
/// # Examples
///
/// ```
/// use veyrheim::http::App;
///
/// let built = App::new().build().unwrap();
/// let _router = built.into_router();
/// ```
pub struct App {
    registry: StateRegistry,
    resources: Vec<&'static ResourceMetadata>,
    #[cfg(feature = "openapi")]
    dto_schemas: Vec<OperationDtoSchemas>,
    binders: Vec<ResourceBinder>,
    decorators: DecoratorRegistry,
    authenticator: Option<Arc<dyn ErasedAuthenticator>>,
    authenticator_type: Option<&'static str>,
    security: SecurityEvaluator,
    hooks: HookRegistry,
    negotiation: NegotiationConfig,
    context_mode: ContextMode,
    api_prefix: String,
    default_cache_headers: Option<CacheHeadersConfig>,
    #[cfg(feature = "cache")]
    cache_purger_type: Option<&'static str>,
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
    #[cfg(feature = "scalar")]
    scalar_custom_html: Option<String>,
    #[cfg(feature = "openapi")]
    openapi_info: crate::openapi::OpenApiInfo,
    #[cfg(feature = "openapi")]
    openapi_customizers: Vec<OpenApiCustomizer>,
    health_route: Option<HealthRouteConfig>,
    root_redirect: Option<String>,
    bind_addr: String,
    #[cfg(feature = "auto-discovery")]
    auto_discover: bool,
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
            #[cfg(feature = "openapi")]
            dto_schemas: Vec::new(),
            binders: Vec::new(),
            decorators: DecoratorRegistry::new(),
            authenticator: None,
            authenticator_type: None,
            security: SecurityEvaluator::new(),
            hooks: HookRegistry::new(),
            negotiation: NegotiationConfig::default(),
            context_mode: ContextMode::default(),
            api_prefix: String::new(),
            default_cache_headers: None,
            #[cfg(feature = "cache")]
            cache_purger_type: None,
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
            #[cfg(feature = "scalar")]
            scalar_custom_html: None,
            #[cfg(feature = "openapi")]
            openapi_info: crate::openapi::OpenApiInfo::default(),
            #[cfg(feature = "openapi")]
            openapi_customizers: Vec::new(),
            health_route: None,
            root_redirect: None,
            bind_addr: "127.0.0.1:3000".to_owned(),
            #[cfg(feature = "auto-discovery")]
            auto_discover: false,
        }
    }

    /// Registers a pluggable [`Authenticator`] extracting an optional [`crate::core::Principal`]
    /// from incoming HTTP headers.
    #[must_use]
    pub fn authenticator<A: Authenticator>(mut self, authenticator: A) -> Self {
        self.authenticator = Some(Arc::new(authenticator));
        self.authenticator_type = Some(std::any::type_name::<A>());
        self
    }

    /// Registers a [`SecurityVoter`] consulted by `is_granted(...)` security rules.
    #[must_use]
    pub fn voter<V: SecurityVoter>(mut self, voter: V) -> Self {
        self.security.add_voter(voter);
        self
    }

    /// Registers a [`LifecycleHook`] invoked across request pipeline stages in registration order.
    #[must_use]
    pub fn hook<H: LifecycleHook>(mut self, hook: H) -> Self {
        self.hooks.push(hook);
        self
    }

    /// Decorates every resolved [`crate::core::ItemProvider`] for resource `R` at startup
    /// without changing `#[derive(ApiResource)]` declarations.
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
        self.decorators.add_item_provider::<R, _>(decorator);
        self
    }

    /// Decorates every resolved [`crate::core::CollectionProvider`] for resource `R` at startup
    /// without changing `#[derive(ApiResource)]` declarations.
    #[must_use]
    pub fn decorate_collection_provider<R, F>(mut self, decorator: F) -> Self
    where
        R: ApiResource,
        F: Fn(Arc<dyn ErasedCollectionProvider<R, ()>>) -> Arc<dyn ErasedCollectionProvider<R, ()>>
            + Send
            + Sync
            + 'static,
    {
        self.decorators.add_collection_provider::<R, _>(decorator);
        self
    }

    /// Decorates every resolved [`crate::core::Processor`] for resource `R` at startup without
    /// changing `#[derive(ApiResource)]` declarations.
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
        self.decorators.add_processor::<R, _>(decorator);
        self
    }

    /// Registers a shared dependency (such as a database pool, HTTP client, or configuration) that
    /// `#[veyrheim::provider(...)]` and `#[veyrheim::processor(...)]` handlers can resolve
    /// automatically at [`App::build`] time without explicit `.provider(...)` / `.processor(...)`
    /// registration.
    #[must_use]
    pub fn state<S: Send + Sync + 'static>(mut self, state: S) -> Self {
        self.registry.insert_state(state);
        self
    }

    /// Registers a state provider instance indexed by its concrete Rust type.
    #[must_use]
    pub fn provider<P: Send + Sync + 'static>(mut self, provider: P) -> Self {
        self.registry.insert(provider);
        self
    }

    /// Registers a state processor instance indexed by its concrete Rust type.
    #[must_use]
    pub fn processor<Pr: Send + Sync + 'static>(mut self, processor: Pr) -> Self {
        self.registry.insert(processor);
        self
    }

    /// Registers an [`crate::core::ApiResource`] type and queues its operations for resolution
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
        #[cfg(feature = "openapi")]
        self.dto_schemas.extend(R::dto_schemas());
        self.binders
            .push(Box::new(|registry, decorators, runtime, routes| {
                let mut resolved = R::resolve_operations(registry)?;
                decorators.apply(&mut resolved);
                mount_resource_operations(resolved, runtime, routes);
                Ok(())
            }));
        self
    }

    /// Enables full compile-time auto-discovery of all linked `#[api_resource]` /
    /// `#[derive(ApiResource)]` resources and all `#[authenticator]`, `#[voter]`, and `#[hook]`
    /// services at [`App::build`] time.
    ///
    /// Resolution runs inside [`App::build`] after all `.state(...)` calls, so builder call order
    /// does not matter. Explicit `.resource::<R>()`, `.authenticator(...)`, `.voter(...)`, and
    /// `.hook(...)` registrations remain compatible and are deduplicated automatically.
    #[cfg(feature = "auto-discovery")]
    #[must_use]
    pub const fn discover(mut self) -> Self {
        self.auto_discover = true;
        self
    }

    /// Configures a built-in JSON health-check endpoint (for example `GET /health`) and documents
    /// it automatically in OpenAPI 3.1 when OpenAPI is enabled.
    #[must_use]
    pub fn health(mut self, config: HealthRouteConfig) -> Self {
        self.health_route = Some(config);
        self
    }

    /// Mounts a temporary redirect (`307 Temporary Redirect`) on `GET /` pointing to `target`
    /// (for example `"/api/scalar"`), unless `"/"` is already occupied by a resource or entrypoint.
    #[must_use]
    pub fn root_redirect(mut self, target: impl Into<String>) -> Self {
        self.root_redirect = Some(target.into());
        self
    }

    /// Configures the TCP bind address used by [`BuiltApp::serve`] (defaults to
    /// `"127.0.0.1:3000"`).
    #[must_use]
    pub fn bind_addr(mut self, addr: impl Into<String>) -> Self {
        self.bind_addr = addr.into();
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

    /// Registers a [`crate::cache::CachePurger`] (such as `InMemoryCachePurger` or
    /// `VarnishBanPurger` with the `varnish` feature) to invalidate canonical resource and
    /// collection IRIs automatically after every write or delete operation.
    #[cfg(feature = "cache")]
    #[must_use]
    pub fn cache_purger<P: crate::cache::CachePurger>(mut self, purger: P) -> Self {
        self.decorators.set_cache_purger(Arc::new(purger));
        self.cache_purger_type = Some(std::any::type_name::<P>());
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

    /// Sets the OpenAPI 3.1 `info` metadata (title, version, description, servers, tags,
    /// contact, license, and security schemes).
    #[cfg(feature = "openapi")]
    #[must_use]
    pub fn openapi_info(mut self, info: crate::openapi::OpenApiInfo) -> Self {
        self.openapi_info = info;
        self
    }

    /// Registers a post-generation OpenAPI 3.1 customizer callback executed before serving
    /// `/docs.json`, Swagger UI, ReDoc, Scalar, or `AppManifest` exports.
    ///
    /// Use this to add extra non-resource paths (such as `/health`), enrich examples, attach
    /// vendor extensions (`x-logo`, `x-tagGroups`), or tailor descriptions for customers.
    #[cfg(feature = "openapi")]
    #[must_use]
    pub fn customize_openapi<F>(mut self, customizer: F) -> Self
    where
        F: FnOnce(&mut crate::openapi::utoipa::openapi::OpenApi) + 'static,
    {
        self.openapi_customizers.push(Box::new(customizer));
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

    /// Replaces the HTML template used by Scalar when [`App::scalar`] is configured.
    ///
    /// The template follows `utoipa-scalar`'s `$spec` placeholder convention (`$spec` is replaced
    /// with the serialized OpenAPI JSON document).
    #[cfg(feature = "scalar")]
    #[must_use]
    pub fn scalar_html(mut self, html: impl Into<String>) -> Self {
        self.scalar_custom_html = Some(html.into());
        self
    }

    /// Validates all provider and processor registrations, builds the Hydra / JSON Schema /
    /// OpenAPI documents, and mounts all HTTP routes into a [`BuiltApp`].
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::MissingBindings`] listing **every** unregistered provider or
    /// processor referenced by any operation, [`BuildError::MissingServiceState`] when an
    /// auto-discovered service requires unregistered state, or [`BuildError::MultipleAuthenticators`]
    /// when more than one `#[authenticator]` is discovered without an explicit override.
    pub fn build(mut self) -> Result<BuiltApp, BuildError> {
        #[cfg(feature = "auto-discovery")]
        if self.auto_discover {
            self = self.apply_auto_discovery()?;
        }

        let resolved_entrypoint = self.resolve_entrypoint_path();
        let hydra_docs_path = self.resolve_hydra_docs_path();
        let hydra_doc_info =
            self.resolve_hydra_doc_info(&hydra_docs_path, resolved_entrypoint.as_deref());
        let runtime = self.build_runtime_config(&hydra_docs_path);

        let mut route_table: BTreeMap<String, MethodRouter> = BTreeMap::new();
        let mut missing: Vec<MissingBinding> = Vec::new();

        for binder in std::mem::take(&mut self.binders) {
            if let Err(mut errs) =
                binder(&self.registry, &self.decorators, &runtime, &mut route_table)
            {
                missing.append(&mut errs);
            }
        }

        if !missing.is_empty() {
            return Err(BuildError::MissingBindings(missing));
        }

        let hydra_docs = build_api_documentation(&hydra_doc_info, &self.resources);

        let mut router = Router::new();
        let mut occupied_paths: Vec<String> = route_table.keys().cloned().collect();
        let mounted_entrypoint = resolved_entrypoint
            .as_ref()
            .filter(|entry| !occupied_paths.iter().any(|p| p == *entry))
            .cloned();
        let hydra_docs_mounted = !occupied_paths.iter().any(|p| p == &hydra_docs_path);

        for (path, method_router) in route_table {
            router = router.route(&path, method_router);
        }

        router = mount_hydra_routes(
            router,
            &self.resources,
            resolved_entrypoint.as_deref(),
            &hydra_docs,
            &occupied_paths,
            &runtime,
        );
        if let Some(entry) = &mounted_entrypoint {
            occupied_paths.push(entry.clone());
        }
        router = mount_json_schema_routes(router, &self.resources, &self.api_prefix, &runtime);

        router = self.mount_builtin_routes(router, &mut occupied_paths);

        #[cfg(feature = "openapi")]
        let openapi = {
            let (updated_router, spec) =
                self.mount_openapi_and_uis(router, resolved_entrypoint.as_deref());
            router = updated_router;
            spec
        };

        let docs_paths = self.resolve_docs_paths();
        let introspection = self.build_introspection(
            &hydra_doc_info,
            mounted_entrypoint,
            hydra_docs_path,
            hydra_docs_mounted,
            docs_paths,
        );

        Ok(BuiltApp {
            router,
            resources: self.resources,
            hydra_docs,
            #[cfg(feature = "openapi")]
            openapi,
            #[cfg(feature = "cache")]
            cache_purger: self.decorators.cache_purger().cloned(),
            introspection,
            bind_addr: self.bind_addr,
        })
    }

    fn mount_builtin_routes(&self, mut router: Router, occupied_paths: &mut Vec<String>) -> Router {
        if let Some(health) = &self.health_route
            && !occupied_paths.iter().any(|p| p == &health.path)
        {
            let service = health.service.clone();
            let version = health.version.clone();
            router = router.route(
                &health.path,
                get(move || {
                    let service = service.clone();
                    let version = version.clone();
                    async move {
                        Json(json!({
                            "status": "ok",
                            "service": service,
                            "version": version,
                        }))
                    }
                }),
            );
            occupied_paths.push(health.path.clone());
        }

        if let Some(target) = &self.root_redirect
            && !occupied_paths.iter().any(|p| p == "/")
        {
            let target = target.clone();
            router = router.route(
                "/",
                get(move || {
                    let target = target.clone();
                    async move { Redirect::temporary(&target) }
                }),
            );
        }

        router
    }

    #[cfg(feature = "auto-discovery")]
    fn apply_auto_discovery(mut self) -> Result<Self, BuildError> {
        self = self.discover_resources();

        if self.authenticator.is_none() {
            let mut auths: Vec<&'static DiscoveredAuthenticator> =
                inventory::iter::<DiscoveredAuthenticator>().collect();
            auths.sort_by_key(|a| (a.type_name)());
            match auths.as_slice() {
                [] => {}
                [single] => {
                    let type_name = (single.type_name)();
                    let built = (single.build)(&self.registry).map_err(|missing_state| {
                        BuildError::MissingServiceState {
                            role: "Authenticator",
                            type_name,
                            missing_state,
                        }
                    })?;
                    self.authenticator = Some(built);
                    self.authenticator_type = Some(type_name);
                }
                many => {
                    return Err(BuildError::MultipleAuthenticators(
                        many.iter().map(|a| (a.type_name)()).collect(),
                    ));
                }
            }
        }

        let mut voters: Vec<&'static DiscoveredVoter> =
            inventory::iter::<DiscoveredVoter>().collect();
        voters.sort_by_key(|v| (v.type_name)());
        for voter in voters {
            let type_name = (voter.type_name)();
            if self.security.voter_type_names().contains(&type_name) {
                continue;
            }
            let built = (voter.build)(&self.registry).map_err(|missing_state| {
                BuildError::MissingServiceState {
                    role: "SecurityVoter",
                    type_name,
                    missing_state,
                }
            })?;
            self.security.add_erased_voter(built, type_name);
        }

        let mut hooks: Vec<&'static DiscoveredHook> = inventory::iter::<DiscoveredHook>().collect();
        hooks.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| (a.type_name)().cmp((b.type_name)()))
        });
        for hook in hooks {
            let type_name = (hook.type_name)();
            if self.hooks.hook_type_names().contains(&type_name) {
                continue;
            }
            let built = (hook.build)(&self.registry).map_err(|missing_state| {
                BuildError::MissingServiceState {
                    role: "LifecycleHook",
                    type_name,
                    missing_state,
                }
            })?;
            self.hooks.push_erased(built, type_name);
        }

        Ok(self)
    }

    fn build_runtime_config(&self, hydra_docs_path: &str) -> RuntimeConfig {
        let hydra_link_header =
            HeaderValue::from_str(&build_hydra_link_header(hydra_docs_path)).ok();
        RuntimeConfig {
            negotiation: self.negotiation,
            context_mode: self.context_mode,
            api_prefix: Arc::from(self.api_prefix.as_str()),
            hydra_docs_path: Arc::from(hydra_docs_path),
            hydra_link_header,
            default_cache_headers: self.default_cache_headers,
            authenticator: self.authenticator.clone(),
            security: self.security.clone(),
            hooks: self.hooks.clone(),
        }
    }

    fn resolve_docs_paths(
        &self,
    ) -> (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        #[cfg(feature = "openapi")]
        {
            let (spec_path, ui_path) = if let Some(ui) = self.resolved_docs_base_path() {
                let spec_p = format!("{ui}.json");
                #[cfg(feature = "swagger-ui")]
                let ui_opt = Some(ui);
                #[cfg(not(feature = "swagger-ui"))]
                let ui_opt = None;
                (Some(spec_p), ui_opt)
            } else {
                (None, None)
            };
            #[cfg(feature = "redoc")]
            let redoc_p = self
                .redoc_path
                .as_deref()
                .map(|p| join_prefix(&self.api_prefix, p));
            #[cfg(not(feature = "redoc"))]
            let redoc_p: Option<String> = None;
            #[cfg(feature = "scalar")]
            let scalar_p = self
                .scalar_path
                .as_deref()
                .map(|p| join_prefix(&self.api_prefix, p));
            #[cfg(not(feature = "scalar"))]
            let scalar_p: Option<String> = None;
            (spec_path, ui_path, redoc_p, scalar_p)
        }
        #[cfg(not(feature = "openapi"))]
        {
            let _ = self;
            (None, None, None, None)
        }
    }

    fn build_introspection(
        &self,
        hydra_doc_info: &HydraDocInfo,
        entrypoint_path: Option<String>,
        hydra_docs_path: String,
        hydra_docs_mounted: bool,
        docs_paths: (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ),
    ) -> AppIntrospection {
        let (openapi_spec_path, swagger_ui_path, redoc_path, scalar_path) = docs_paths;

        #[cfg(feature = "openapi")]
        let (title, version, description) = {
            let _ = hydra_doc_info;
            (
                self.openapi_info.title.clone(),
                self.openapi_info.version.clone(),
                self.openapi_info.description.clone(),
            )
        };
        #[cfg(not(feature = "openapi"))]
        let (title, version, description) = (
            hydra_doc_info.title.clone(),
            crate::VERSION.to_owned(),
            hydra_doc_info.description.clone(),
        );

        #[cfg(feature = "cache")]
        let cache_purger_type = self.cache_purger_type;
        #[cfg(not(feature = "cache"))]
        let cache_purger_type: Option<&'static str> = None;

        AppIntrospection {
            title,
            version,
            description,
            context_mode: self.context_mode,
            allow_json_media_type_alias: self.negotiation.allow_json_media_type_alias,
            default_cache_headers: self.default_cache_headers,
            api_prefix: self.api_prefix.clone(),
            entrypoint_path,
            hydra_docs_path,
            hydra_docs_mounted,
            openapi_spec_path,
            swagger_ui_path,
            redoc_path,
            scalar_path,
            authenticator_type: self.authenticator_type,
            voter_type_names: self.security.voter_type_names().to_vec(),
            state_type_names: self.registry.state_type_names().to_vec(),
            instance_type_names: self.registry.instance_type_names().to_vec(),
            hook_type_names: self.hooks.hook_type_names().to_vec(),
            cache_purger_type,
        }
    }

    #[cfg(feature = "openapi")]
    fn resolved_docs_base_path(&self) -> Option<String> {
        let docs_path = self.docs_path.as_deref()?;
        let prefixed = join_prefix(&self.api_prefix, docs_path);
        let trimmed = prefixed.trim_end_matches('/');
        Some(if trimmed.is_empty() {
            join_prefix(&self.api_prefix, "/docs")
        } else {
            trimmed.to_owned()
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
        if let Some(base) = self.resolved_docs_base_path() {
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
    fn mount_openapi_and_uis(
        &mut self,
        mut router: Router,
        entrypoint_path: Option<&str>,
    ) -> (Router, Option<crate::openapi::utoipa::openapi::OpenApi>) {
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
        } else {
            openapi_info = openapi_info.hide_entrypoint();
        }

        let mut spec = crate::openapi::build_openapi_with_schemas(
            &openapi_info,
            &self.resources,
            &self.dto_schemas,
        );
        if let Some(health) = &self.health_route {
            crate::openapi::register_health_endpoint(
                &mut spec,
                &health.path,
                &health.service,
                &health.version,
                &health.tag,
            );
        }
        for customizer in std::mem::take(&mut self.openapi_customizers) {
            customizer(&mut spec);
        }

        if let Some(ui_path) = self.resolved_docs_base_path() {
            let spec_path = format!("{ui_path}.json");
            router = crate::http::docs::mount_openapi_routes(router, &ui_path, &spec_path, &spec);
        }

        #[cfg(feature = "redoc")]
        if let Some(redoc_path) = &self.redoc_path {
            use utoipa_redoc::{Redoc, Servable};
            let path = join_prefix(&self.api_prefix, redoc_path);
            let html = crate::http::docs::render_redoc_html(&spec.info.title);
            router = router.merge(Redoc::with_url(path, spec.clone()).custom_html(html));
        }

        #[cfg(feature = "scalar")]
        if let Some(scalar_path) = &self.scalar_path {
            use utoipa_scalar::{Scalar, Servable};
            let path = join_prefix(&self.api_prefix, scalar_path);
            let mut scalar = Scalar::with_url(path, spec.clone()).title(spec.info.title.clone());
            if let Some(html) = self.scalar_custom_html.take() {
                scalar = scalar.custom_html(html);
            }
            router = router.merge(scalar);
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

/// Registration handle submitted via `inventory` by `#[veyrheim::authenticator(...)]`.
#[cfg(feature = "auto-discovery")]
#[derive(Debug, Clone, Copy)]
pub struct DiscoveredAuthenticator {
    /// Function returning the concrete Rust type name of the authenticator.
    pub type_name: fn() -> &'static str,
    /// Startup factory constructing the authenticator from [`StateRegistry`].
    pub build: fn(&StateRegistry) -> Result<Arc<dyn ErasedAuthenticator>, &'static str>,
}

#[cfg(feature = "auto-discovery")]
inventory::collect!(DiscoveredAuthenticator);

/// Registration handle submitted via `inventory` by `#[veyrheim::voter(...)]`.
#[cfg(feature = "auto-discovery")]
#[derive(Debug, Clone, Copy)]
pub struct DiscoveredVoter {
    /// Function returning the concrete Rust type name of the security voter.
    pub type_name: fn() -> &'static str,
    /// Startup factory constructing the voter from [`StateRegistry`].
    pub build: fn(&StateRegistry) -> Result<Arc<dyn ErasedSecurityVoter>, &'static str>,
}

#[cfg(feature = "auto-discovery")]
inventory::collect!(DiscoveredVoter);

/// Registration handle submitted via `inventory` by `#[veyrheim::hook(...)]`.
#[cfg(feature = "auto-discovery")]
#[derive(Debug, Clone, Copy)]
pub struct DiscoveredHook {
    /// Function returning the concrete Rust type name of the lifecycle hook.
    pub type_name: fn() -> &'static str,
    /// Execution priority (higher runs earlier; defaults to `0`).
    pub priority: i32,
    /// Startup factory constructing the hook from [`StateRegistry`].
    pub build: fn(&StateRegistry) -> Result<Arc<dyn ErasedLifecycleHook>, &'static str>,
}

#[cfg(feature = "auto-discovery")]
inventory::collect!(DiscoveredHook);

/// Validated, ready-to-serve Veyrheim application.
pub struct BuiltApp {
    pub(crate) router: Router,
    pub(crate) resources: Vec<&'static ResourceMetadata>,
    pub(crate) hydra_docs: Value,
    #[cfg(feature = "openapi")]
    pub(crate) openapi: Option<crate::openapi::utoipa::openapi::OpenApi>,
    #[cfg(feature = "cache")]
    pub(crate) cache_purger: Option<Arc<dyn crate::cache::ErasedCachePurger>>,
    pub(crate) introspection: AppIntrospection,
    pub(crate) bind_addr: String,
}

impl BuiltApp {
    /// Consumes this [`BuiltApp`] and returns the configured [`axum::Router`].
    pub fn into_router(self) -> Router {
        self.router
    }

    /// Returns the configured TCP bind address (defaults to `"127.0.0.1:3000"`).
    pub fn bind_addr(&self) -> &str {
        &self.bind_addr
    }

    /// Runs `veyrheim-cli` introspection/purge hooks if requested, then binds [`Self::bind_addr`]
    /// and serves HTTP traffic via Axum.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if CLI hook handling, TCP binding, or serving fails.
    pub async fn serve(self) -> std::io::Result<()> {
        let addr = self.bind_addr.clone();
        self.serve_on(&addr).await
    }

    /// Runs `veyrheim-cli` introspection/purge hooks if requested, then binds `addr` and serves
    /// HTTP traffic via Axum.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if CLI hook handling, TCP binding, or serving fails.
    pub async fn serve_on(self, addr: &str) -> std::io::Result<()> {
        if self.handle_cli_hook().await? {
            return Ok(());
        }
        let listener = tokio::net::TcpListener::bind(addr).await?;
        axum::serve(listener, self.into_router()).await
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
    pub const fn openapi(&self) -> Option<&crate::openapi::utoipa::openapi::OpenApi> {
        self.openapi.as_ref()
    }

    /// Builds a standalone JSON Schema Draft 2020-12 document for the registered resource named
    /// `short_name` and representation `target`.
    pub fn json_schema(&self, short_name: &str, target: SchemaTarget) -> Option<Value> {
        self.resources
            .iter()
            .find(|r| r.short_name == short_name)
            .map(|meta| build_resource_json_schema(meta, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        AuthRequest, HookEvent, MANIFEST_BEGIN_MARKER, MANIFEST_END_MARKER,
        MANIFEST_SCHEMA_VERSION, ManifestSource, Principal, RouteKind,
    };

    struct DummyAuth;

    impl Authenticator for DummyAuth {
        fn authenticate(
            &self,
            _request: &AuthRequest,
        ) -> impl std::future::Future<Output = Result<Option<Principal>, crate::core::ApiError>> + Send
        {
            std::future::ready(Ok(None))
        }
    }

    struct DummyHook;

    impl LifecycleHook for DummyHook {
        fn on_event(
            &self,
            _event: &HookEvent<'_>,
        ) -> impl std::future::Future<Output = Result<(), crate::core::ApiError>> + Send {
            std::future::ready(Ok(()))
        }
    }

    #[derive(Clone)]
    struct DummyState;

    #[test]
    fn built_app_manifest_captures_security_container_and_routes() {
        let built = App::new()
            .prefix("/api")
            .authenticator(DummyAuth)
            .hook(DummyHook)
            .state(DummyState)
            .build()
            .expect("build app");

        let manifest = built.manifest();
        assert_eq!(manifest.schema_version, MANIFEST_SCHEMA_VERSION);
        assert_eq!(manifest.source, ManifestSource::AppHook);
        assert_eq!(manifest.endpoints.api_prefix, "/api");
        assert_eq!(manifest.endpoints.entrypoint.as_deref(), Some("/api"));
        assert_eq!(manifest.endpoints.hydra_docs, "/api/docs.jsonld");
        assert!(
            manifest
                .security
                .authenticator
                .as_deref()
                .is_some_and(|s| s.ends_with("DummyAuth"))
        );
        assert_eq!(manifest.container.hooks.len(), 1);
        assert!(manifest.container.hooks[0].ends_with("DummyHook"));
        assert_eq!(manifest.container.states.len(), 1);
        assert!(manifest.container.states[0].ends_with("DummyState"));
        assert!(
            manifest
                .routes
                .iter()
                .any(|r| r.kind == RouteKind::HydraEntrypoint && r.path == "/api")
        );
        assert!(
            manifest
                .routes
                .iter()
                .any(|r| r.kind == RouteKind::HydraDocs && r.path == "/api/docs.jsonld")
        );
        assert!(manifest.hydra_docs.is_some());
    }

    #[test]
    fn app_builder_options_configure_endpoints_negotiation_and_context_mode() {
        let built = App::new()
            .prefix("/v1/")
            .disable_entrypoint()
            .hydra_docs_path("/vocab.jsonld")
            .hydra_docs_info(HydraDocInfo::new("Custom Hydra", "/v1/vocab.jsonld"))
            .allow_json_media_type_alias(true)
            .jsonld_context_mode(ContextMode::Inline)
            .build()
            .expect("build app");

        let manifest = built.manifest();
        assert_eq!(manifest.endpoints.api_prefix, "/v1");
        assert_eq!(manifest.endpoints.entrypoint, None);
        assert_eq!(manifest.endpoints.hydra_docs, "/v1/vocab.jsonld");
        assert!(manifest.allow_json_media_type_alias);
        assert_eq!(manifest.context_mode, "inline");
        assert!(
            !manifest
                .routes
                .iter()
                .any(|r| r.kind == RouteKind::HydraEntrypoint)
        );
    }

    #[cfg(feature = "openapi")]
    #[test]
    fn app_builder_openapi_docs_and_customizer_options() {
        let mut app = App::new()
            .prefix("/api")
            .docs("/docs/")
            .customize_openapi(|spec| {
                spec.info.title = "Customized Title".to_owned();
            });
        #[cfg(feature = "redoc")]
        {
            app = app.redoc("/redoc");
        }
        #[cfg(feature = "scalar")]
        {
            app = app
                .scalar("/scalar")
                .scalar_html("<html><title>$title</title>$spec</html>");
        }
        let built = app.build().expect("build app");
        let spec = built.openapi().expect("openapi spec generated");
        assert_eq!(spec.info.title, "Customized Title");
        assert!(built.json_schema("Unknown", SchemaTarget::Item).is_none());

        let manifest = built.manifest();
        assert_eq!(
            manifest.endpoints.openapi_spec.as_deref(),
            Some("/api/docs.json")
        );
        assert_eq!(manifest.endpoints.hydra_docs, "/api/docs.jsonld");
        #[cfg(feature = "swagger-ui")]
        assert_eq!(manifest.endpoints.swagger_ui.as_deref(), Some("/api/docs"));
        #[cfg(feature = "redoc")]
        assert_eq!(manifest.endpoints.redoc.as_deref(), Some("/api/redoc"));
        #[cfg(feature = "scalar")]
        assert_eq!(manifest.endpoints.scalar.as_deref(), Some("/api/scalar"));
    }

    #[tokio::test]
    async fn cli_hooks_pass_through_by_default_and_write_manifest_when_triggered() {
        let built = App::new().build().expect("build app");
        assert!(!built.handle_inspect_cli().expect("inspect cli"));
        assert!(!built.handle_cli_hook().await.expect("cli hook"));

        let mut buf = Vec::new();
        assert!(
            !built
                .write_inspect_manifest(false, false, &mut buf)
                .expect("untriggered")
        );
        assert_eq!(buf, Vec::<u8>::new());

        assert!(
            built
                .write_inspect_manifest(true, false, &mut buf)
                .expect("unframed")
        );
        let unframed = String::from_utf8(buf).expect("utf8");
        assert!(unframed.contains("\"schema_version\""));
        assert!(!unframed.contains(MANIFEST_BEGIN_MARKER));

        let mut framed_buf = Vec::new();
        assert!(
            built
                .write_inspect_manifest(true, true, &mut framed_buf)
                .expect("framed")
        );
        let framed = String::from_utf8(framed_buf).expect("utf8");
        assert!(framed.contains(MANIFEST_BEGIN_MARKER));
        assert!(framed.contains(MANIFEST_END_MARKER));
    }

    #[tokio::test]
    async fn purge_iris_errors_without_purger() {
        let built = App::new().build().expect("build app");
        let mut buf = Vec::new();
        let err = built
            .execute_purge_iris("/books/1, /books/2", &mut buf)
            .await
            .expect_err("purge without purger fails");
        assert_ne!(err.to_string(), "");
    }

    #[cfg(feature = "cache")]
    #[tokio::test]
    async fn purge_iris_succeeds_with_configured_purger() {
        let purger = crate::cache::InMemoryCachePurger::new();
        let purger_handle = purger.clone();
        let built = App::new().cache_purger(purger).build().expect("build app");
        let mut buf = Vec::new();
        let ran = built
            .execute_purge_iris("/books/1, , /books/2 ", &mut buf)
            .await
            .expect("purge succeeds");
        assert!(ran);
        assert_eq!(
            purger_handle.purged_tags(),
            vec!["/books/1".to_owned(), "/books/2".to_owned()]
        );
        let output = String::from_utf8(buf).expect("utf8");
        assert!(output.contains("/books/1"));
        assert!(output.contains("/books/2"));
    }
}

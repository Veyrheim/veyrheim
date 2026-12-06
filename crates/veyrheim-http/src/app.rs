//! Application builder (`App`), fail-fast startup validation (`BuildError`), Hydra endpoints
//! (`/`, `/contexts/*`, `/docs.jsonld`), OpenAPI / JSON Schema endpoints, and router assembly.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::routing::{MethodRouter, get};
use http::{HeaderMap, HeaderValue};
use serde_json::Value;
use thiserror::Error;
#[cfg(feature = "openapi")]
use veyrheim_core::OperationDtoSchemas;
use veyrheim_core::{
    ApiResource, AppManifest, Authenticator, CacheHeadersConfig, CacheManifest, ContainerManifest,
    EndpointsManifest, ErasedAuthenticator, ErasedCollectionProvider, ErasedItemProvider,
    ErasedProcessor, HookRegistry, LifecycleHook, MANIFEST_ARG, MANIFEST_BEGIN_MARKER,
    MANIFEST_END_MARKER, MANIFEST_ENV_VAR, MANIFEST_FRAMED_ENV_VAR, MANIFEST_SCHEMA_VERSION,
    ManifestSource, MissingBinding, OperationKind, PURGE_IRIS_ARG, PURGE_IRIS_ENV_VAR,
    ResolveOperations, ResourceManifest, ResourceMetadata, RouteKind, RouteManifest,
    SecurityEvaluator, SecurityManifest, SecurityVoter, StateRegistry, StatusCode,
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

#[cfg(feature = "openapi")]
type OpenApiCustomizer = Box<dyn FnOnce(&mut veyrheim_openapi::utoipa::openapi::OpenApi)>;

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
///
/// # Examples
///
/// ```
/// use veyrheim_http::App;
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
    cache_purger: Option<Arc<dyn veyrheim_cache::ErasedCachePurger>>,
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
    openapi_info: veyrheim_openapi::OpenApiInfo,
    #[cfg(feature = "openapi")]
    openapi_customizers: Vec<OpenApiCustomizer>,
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
            cache_purger: None,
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
            openapi_info: veyrheim_openapi::OpenApiInfo::default(),
            #[cfg(feature = "openapi")]
            openapi_customizers: Vec::new(),
        }
    }

    /// Registers a pluggable [`Authenticator`] extracting an optional [`veyrheim_core::Principal`]
    /// from incoming HTTP headers.
    #[must_use]
    pub fn authenticator<A: Authenticator>(mut self, authenticator: A) -> Self {
        self.authenticator = Some(Arc::new(authenticator));
        self.authenticator_type = Some(std::any::type_name::<A>());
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
        #[cfg(feature = "openapi")]
        self.dto_schemas.extend(R::dto_schemas());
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
    pub fn openapi_info(mut self, info: veyrheim_openapi::OpenApiInfo) -> Self {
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
        F: FnOnce(&mut veyrheim_openapi::utoipa::openapi::OpenApi) + 'static,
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

    /// Overrides the HTML template rendered by Scalar (must contain `$spec` and optionally
    /// `$title`).
    #[cfg(feature = "scalar")]
    #[must_use]
    pub fn scalar_html(mut self, html: impl Into<String>) -> Self {
        self.scalar_custom_html = Some(html.into());
        self
    }

    /// Validates all provider/processor registrations across every registered resource, freezes
    /// resolved `Arc` handles into HTTP route handlers, and builds the application.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::MissingBindings`] listing **every** unregistered provider or
    /// processor referenced by any operation.
    #[allow(clippy::too_many_lines)]
    pub fn build(mut self) -> Result<BuiltApp, BuildError> {
        let resolved_entrypoint = self.resolve_entrypoint_path();
        let hydra_docs_path = self.resolve_hydra_docs_path();
        let hydra_doc_info =
            self.resolve_hydra_doc_info(&hydra_docs_path, resolved_entrypoint.as_deref());
        let hydra_link_header =
            HeaderValue::from_str(&build_hydra_link_header(&hydra_docs_path)).ok();

        let runtime = RuntimeConfig {
            negotiation: self.negotiation,
            context_mode: self.context_mode,
            api_prefix: Arc::from(self.api_prefix.as_str()),
            hydra_docs_path: Arc::from(hydra_docs_path.as_str()),
            hydra_link_header,
            default_cache_headers: self.default_cache_headers,
            authenticator: self.authenticator.clone(),
            security: self.security.clone(),
            hooks: self.hooks.clone(),
        };

        let global_hooks = GlobalProcessorHooks {
            #[cfg(feature = "cache")]
            cache_purger: self.cache_purger.clone(),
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
        let (openapi, openapi_spec_path, swagger_ui_path, redoc_path, scalar_path) = {
            let (updated_router, spec) =
                self.mount_openapi_and_schemas(router, resolved_entrypoint.as_deref(), &runtime);
            router = updated_router;
            let (spec_path, ui_path) = if let Some(docs_path) = &self.docs_path {
                let prefixed = join_prefix(&self.api_prefix, docs_path);
                let trimmed = prefixed.trim_end_matches('/');
                let ui = if trimmed.is_empty() {
                    join_prefix(&self.api_prefix, "/docs")
                } else {
                    trimmed.to_owned()
                };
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
            (spec, spec_path, ui_path, redoc_p, scalar_p)
        };

        #[cfg(not(feature = "openapi"))]
        let (openapi_spec_path, swagger_ui_path, redoc_path, scalar_path): (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = (None, None, None, None);

        let mounted_entrypoint =
            resolved_entrypoint.filter(|entry| !occupied_paths.iter().any(|p| p == entry));
        let hydra_docs_mounted = !occupied_paths.iter().any(|p| p == &hydra_docs_path);

        #[cfg(feature = "openapi")]
        let (title, version, description) = (
            self.openapi_info.title.clone(),
            self.openapi_info.version.clone(),
            self.openapi_info.description.clone(),
        );
        #[cfg(not(feature = "openapi"))]
        let (title, version, description) = (
            hydra_doc_info.title.clone(),
            veyrheim_core::VERSION.to_owned(),
            hydra_doc_info.description.clone(),
        );

        #[cfg(feature = "cache")]
        let cache_purger_type = self.cache_purger_type;
        #[cfg(not(feature = "cache"))]
        let cache_purger_type: Option<&'static str> = None;

        let introspection = AppIntrospection {
            title,
            version,
            description,
            context_mode: self.context_mode,
            allow_json_media_type_alias: self.negotiation.allow_json_media_type_alias,
            default_cache_headers: self.default_cache_headers,
            api_prefix: self.api_prefix,
            entrypoint_path: mounted_entrypoint,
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
        };

        Ok(BuiltApp {
            router,
            resources: self.resources,
            hydra_docs,
            #[cfg(feature = "openapi")]
            openapi,
            #[cfg(feature = "cache")]
            cache_purger: self.cache_purger,
            introspection,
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
        &mut self,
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

        let mut spec = veyrheim_openapi::build_openapi_with_schemas(
            &openapi_info,
            &self.resources,
            &self.dto_schemas,
        );
        for customizer in std::mem::take(&mut self.openapi_customizers) {
            customizer(&mut spec);
        }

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
            let html = render_redoc_html(&spec.info.title);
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

fn apply_global_processor_hooks<R: ApiResource>(
    resolved: &mut veyrheim_core::ResolvedResourceOperations<R>,
    hooks: &GlobalProcessorHooks,
    _runtime: &RuntimeConfig,
) {
    #[cfg(not(feature = "cache"))]
    let _ = (resolved, hooks);

    #[cfg(feature = "cache")]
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

        if let Some(purger) = &hooks.cache_purger {
            let inner = Arc::clone(processor_slot);
            *processor_slot = Arc::new(veyrheim_cache::ErasedInvalidatingDecorator::new(
                inner,
                Arc::clone(purger),
                false,
            ));
        }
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

#[cfg(feature = "redoc")]
fn render_redoc_html(title: &str) -> String {
    let escaped = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    REDOC_ESM_HTML.replace("<title>ReDoc</title>", &format!("<title>{escaped}</title>"))
}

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
                .url(spec_path.to_owned(), spec.clone())
                .config(
                    utoipa_swagger_ui::Config::default()
                        .persist_authorization(true)
                        .filter(true)
                        .try_it_out_enabled(true)
                        .display_request_duration(true)
                        .deep_linking(true)
                        .doc_expansion("list"),
                ),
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

struct AppIntrospection {
    title: String,
    version: String,
    description: Option<String>,
    context_mode: ContextMode,
    allow_json_media_type_alias: bool,
    default_cache_headers: Option<CacheHeadersConfig>,
    api_prefix: String,
    entrypoint_path: Option<String>,
    hydra_docs_path: String,
    hydra_docs_mounted: bool,
    openapi_spec_path: Option<String>,
    swagger_ui_path: Option<String>,
    redoc_path: Option<String>,
    scalar_path: Option<String>,
    authenticator_type: Option<&'static str>,
    voter_type_names: Vec<&'static str>,
    state_type_names: Vec<&'static str>,
    instance_type_names: Vec<&'static str>,
    hook_type_names: Vec<&'static str>,
    cache_purger_type: Option<&'static str>,
}

/// Validated, ready-to-serve Veyrheim application.
pub struct BuiltApp {
    router: Router,
    resources: Vec<&'static ResourceMetadata>,
    hydra_docs: Value,
    #[cfg(feature = "openapi")]
    openapi: Option<veyrheim_openapi::utoipa::openapi::OpenApi>,
    #[cfg(feature = "cache")]
    cache_purger: Option<Arc<dyn veyrheim_cache::ErasedCachePurger>>,
    introspection: AppIntrospection,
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

    /// Builds a complete compile-time [`AppManifest`] describing this application's resources,
    /// routes, security configuration, container dependencies, Hydra documentation, and OpenAPI
    /// specification.
    ///
    /// Built lazily on demand so normal HTTP server startup incurs zero manifest allocation.
    #[allow(clippy::too_many_lines)]
    pub fn manifest(&self) -> AppManifest {
        let info = &self.introspection;
        let context_mode = match info.context_mode {
            ContextMode::External => "external",
            ContextMode::Inline => "inline",
        };

        let mut routes = Vec::new();
        for resource in &self.resources {
            for op in resource.operations {
                let kind = if op.is_subresource {
                    RouteKind::Subresource
                } else if op.kind == OperationKind::Custom {
                    RouteKind::CustomOperation
                } else {
                    RouteKind::ResourceOperation
                };
                routes.push(RouteManifest {
                    method: op.method.as_str().to_owned(),
                    path: op.uri_template.to_owned(),
                    name: op.name.to_owned(),
                    kind,
                    resource: Some(resource.short_name.to_owned()),
                    handler: op
                        .processor_type
                        .or(op.provider_type)
                        .map(ToOwned::to_owned),
                    security: op.security.or(resource.security).map(ToString::to_string),
                    deprecated: op.deprecated,
                    status_code: op.status_code.as_u16(),
                    summary: op.summary.map(ToOwned::to_owned),
                });
            }
        }

        if let Some(entry_path) = &info.entrypoint_path {
            routes.push(framework_get_route(
                entry_path.clone(),
                "hydra_entrypoint".to_owned(),
                RouteKind::HydraEntrypoint,
                None,
                Some("Hydra API Entrypoint".to_owned()),
            ));
        }

        routes.push(framework_get_route(
            join_prefix(&info.api_prefix, "/contexts/Entrypoint"),
            "hydra_context_entrypoint".to_owned(),
            RouteKind::HydraContext,
            None,
            Some("JSON-LD @context for Entrypoint".to_owned()),
        ));
        routes.push(framework_get_route(
            join_prefix(&info.api_prefix, "/contexts/Error"),
            "hydra_context_error".to_owned(),
            RouteKind::HydraContext,
            None,
            Some("JSON-LD @context for Error".to_owned()),
        ));
        routes.push(framework_get_route(
            join_prefix(&info.api_prefix, "/contexts/ConstraintViolation"),
            "hydra_context_constraint_violation".to_owned(),
            RouteKind::HydraContext,
            None,
            Some("JSON-LD @context for ConstraintViolation".to_owned()),
        ));

        for resource in &self.resources {
            routes.push(framework_get_route(
                join_prefix(
                    &info.api_prefix,
                    &format!("/contexts/{}", resource.short_name),
                ),
                format!("hydra_context_{}", resource.short_name.to_ascii_lowercase()),
                RouteKind::HydraContext,
                Some(resource.short_name.to_owned()),
                Some(format!("JSON-LD @context for {}", resource.short_name)),
            ));
        }

        if info.hydra_docs_mounted {
            routes.push(framework_get_route(
                info.hydra_docs_path.clone(),
                "hydra_docs".to_owned(),
                RouteKind::HydraDocs,
                None,
                Some("Hydra ApiDocumentation".to_owned()),
            ));
        }

        #[cfg(feature = "openapi")]
        {
            for resource in &self.resources {
                routes.push(framework_get_route(
                    join_prefix(
                        &info.api_prefix,
                        &format!("/schemas/{}.json", resource.short_name),
                    ),
                    format!("json_schema_{}", resource.short_name.to_ascii_lowercase()),
                    RouteKind::JsonSchema,
                    Some(resource.short_name.to_owned()),
                    Some(format!("JSON Schema for {}", resource.short_name)),
                ));
            }
            routes.push(framework_get_route(
                join_prefix(&info.api_prefix, "/schemas/HydraError.json"),
                "json_schema_hydra_error".to_owned(),
                RouteKind::JsonSchema,
                None,
                Some("JSON Schema for HydraError".to_owned()),
            ));
            routes.push(framework_get_route(
                join_prefix(&info.api_prefix, "/schemas/ConstraintViolation.json"),
                "json_schema_constraint_violation".to_owned(),
                RouteKind::JsonSchema,
                None,
                Some("JSON Schema for ConstraintViolation".to_owned()),
            ));
        }

        if let Some(spec_path) = &info.openapi_spec_path {
            routes.push(framework_get_route(
                spec_path.clone(),
                "openapi_spec".to_owned(),
                RouteKind::OpenApiSpec,
                None,
                Some("OpenAPI 3.1 JSON specification".to_owned()),
            ));
        }
        if let Some(ui_path) = &info.swagger_ui_path {
            routes.push(framework_get_route(
                ui_path.clone(),
                "swagger_ui".to_owned(),
                RouteKind::DocsUi,
                None,
                Some("Swagger UI".to_owned()),
            ));
        }
        if let Some(redoc_path) = &info.redoc_path {
            routes.push(framework_get_route(
                redoc_path.clone(),
                "redoc_ui".to_owned(),
                RouteKind::DocsUi,
                None,
                Some("ReDoc UI".to_owned()),
            ));
        }
        if let Some(scalar_path) = &info.scalar_path {
            routes.push(framework_get_route(
                scalar_path.clone(),
                "scalar_ui".to_owned(),
                RouteKind::DocsUi,
                None,
                Some("Scalar UI".to_owned()),
            ));
        }

        #[cfg(feature = "openapi")]
        let openapi = self
            .openapi
            .as_ref()
            .and_then(|spec| serde_json::to_value(spec).ok());
        #[cfg(not(feature = "openapi"))]
        let openapi = None;

        AppManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            source: ManifestSource::AppHook,
            veyrheim_version: veyrheim_core::VERSION.to_owned(),
            title: info.title.clone(),
            version: info.version.clone(),
            description: info.description.clone(),
            context_mode: context_mode.to_owned(),
            allow_json_media_type_alias: info.allow_json_media_type_alias,
            default_cache_headers: info.default_cache_headers.map(CacheManifest::from),
            endpoints: EndpointsManifest {
                api_prefix: info.api_prefix.clone(),
                entrypoint: info.entrypoint_path.clone(),
                hydra_docs: info.hydra_docs_path.clone(),
                openapi_spec: info.openapi_spec_path.clone(),
                swagger_ui: info.swagger_ui_path.clone(),
                redoc: info.redoc_path.clone(),
                scalar: info.scalar_path.clone(),
            },
            security: SecurityManifest {
                authenticator: info.authenticator_type.map(ToOwned::to_owned),
                voters: info
                    .voter_type_names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
            },
            container: ContainerManifest {
                states: info
                    .state_type_names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                instances: info
                    .instance_type_names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                hooks: info
                    .hook_type_names
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                cache_purger: info.cache_purger_type.map(ToOwned::to_owned),
            },
            resources: self
                .resources
                .iter()
                .map(|meta| ResourceManifest::from(*meta))
                .collect(),
            routes,
            hydra_docs: Some(self.hydra_docs.clone()),
            openapi,
        }
    }

    /// Checks whether CLI inspection (`--veyrheim-inspect` or `VEYRHEIM_INSPECT=1`) was
    /// requested. When triggered, writes the serialized [`AppManifest`] JSON to stdout, flushes
    /// it, and returns `Ok(true)` so the binary can exit cleanly before binding a socket.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if serializing or writing to stdout fails.
    pub fn handle_inspect_cli(&self) -> std::io::Result<bool> {
        let triggered =
            std::env::args().any(|arg| arg == MANIFEST_ARG) || env_flag_enabled(MANIFEST_ENV_VAR);
        if !triggered {
            return Ok(false);
        }

        let manifest = self.manifest();
        let json = serde_json::to_string_pretty(&manifest).map_err(std::io::Error::other)?;
        let mut stdout = std::io::stdout().lock();
        if env_flag_enabled(MANIFEST_FRAMED_ENV_VAR) {
            writeln!(stdout, "{MANIFEST_BEGIN_MARKER}")?;
            writeln!(stdout, "{json}")?;
            writeln!(stdout, "{MANIFEST_END_MARKER}")?;
        } else {
            writeln!(stdout, "{json}")?;
        }
        stdout.flush()?;
        Ok(true)
    }

    /// Handles opt-in `veyrheim-cli` introspection and cache-purge hooks before starting the HTTP
    /// server.
    ///
    /// Returns `Ok(true)` when a CLI hook was executed and the caller should exit immediately, or
    /// `Ok(false)` when normal server startup should proceed.
    ///
    /// # Errors
    ///
    /// Returns [`std::io::Error`] if manifest output fails, cache purging fails, or cache purging
    /// was requested without a configured purger.
    pub async fn handle_cli_hook(&self) -> std::io::Result<bool> {
        if self.handle_inspect_cli()? {
            return Ok(true);
        }

        let Some(raw_iris) = read_purge_iris_arg_or_env() else {
            return Ok(false);
        };

        let iris: Vec<String> = raw_iris
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();

        #[cfg(feature = "cache")]
        {
            let Some(purger) = &self.cache_purger else {
                return Err(std::io::Error::other(
                    "No cache purger is configured on this Veyrheim application.",
                ));
            };
            purger
                .purge_erased(&iris)
                .await
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            let summary = serde_json::json!({
                "purged": iris,
                "purger": self.introspection.cache_purger_type,
            });
            let mut stdout = std::io::stdout().lock();
            writeln!(
                stdout,
                "{}",
                serde_json::to_string_pretty(&summary).map_err(std::io::Error::other)?
            )?;
            stdout.flush()?;
            Ok(true)
        }

        #[cfg(not(feature = "cache"))]
        {
            let _ = iris;
            Err(std::io::Error::other(
                "Cache purging requires the `cache` feature on `veyrheim-http`.",
            ))
        }
    }
}

fn framework_get_route(
    path: String,
    name: String,
    kind: RouteKind,
    resource: Option<String>,
    summary: Option<String>,
) -> RouteManifest {
    RouteManifest {
        method: "GET".to_owned(),
        path,
        name,
        kind,
        resource,
        handler: None,
        security: None,
        deprecated: false,
        status_code: 200,
        summary,
    }
}

fn env_flag_enabled(var: &str) -> bool {
    std::env::var(var).is_ok_and(|val| val == "1" || val.eq_ignore_ascii_case("true"))
}

fn read_purge_iris_arg_or_env() -> Option<String> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == PURGE_IRIS_ARG {
            return args.next();
        }
        if let Some(rest) = arg.strip_prefix(&format!("{PURGE_IRIS_ARG}=")) {
            return Some(rest.to_owned());
        }
    }
    std::env::var(PURGE_IRIS_ENV_VAR)
        .ok()
        .filter(|val| !val.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyrheim_core::{AuthRequest, HookEvent, Principal};

    struct DummyAuth;

    impl Authenticator for DummyAuth {
        fn authenticate(
            &self,
            _request: &AuthRequest,
        ) -> impl std::future::Future<Output = Result<Option<Principal>, veyrheim_core::ApiError>> + Send
        {
            std::future::ready(Ok(None))
        }
    }

    struct DummyHook;

    impl LifecycleHook for DummyHook {
        fn on_event(
            &self,
            _event: &HookEvent<'_>,
        ) -> impl std::future::Future<Output = Result<(), veyrheim_core::ApiError>> + Send {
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
}

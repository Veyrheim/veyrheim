//! Application builder (`App`), fail-fast startup validation (`BuildError`), and router assembly.

use std::collections::BTreeMap;
use std::fmt;

use axum::Router;
use axum::routing::MethodRouter;
use thiserror::Error;
use veyrheim_core::{MissingBinding, ResolveOperations, ResourceMetadata, StateRegistry};
use veyrheim_jsonld::ContextMode;

use crate::handlers::{RuntimeConfig, mount_resource_operations};
use crate::negotiation::NegotiationConfig;

type ResourceBinder = Box<
    dyn FnOnce(
        &StateRegistry,
        RuntimeConfig,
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
/// register resources with [`App::resource`], optionally enable interactive docs with
/// [`App::docs`], and call [`App::build`] to validate every binding at startup.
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
    negotiation: NegotiationConfig,
    context_mode: ContextMode,
    #[cfg(feature = "openapi")]
    docs_path: Option<String>,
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
            negotiation: NegotiationConfig::default(),
            context_mode: ContextMode::default(),
            #[cfg(feature = "openapi")]
            docs_path: None,
            #[cfg(feature = "openapi")]
            openapi_info: veyrheim_openapi::OpenApiInfo::default(),
        }
    }

    /// Registers a concrete state provider instance (implementing `ItemProvider` and/or
    /// `CollectionProvider`).
    #[must_use]
    pub fn provider<P: Send + Sync + 'static>(mut self, provider: P) -> Self {
        self.registry.insert(provider);
        self
    }

    /// Registers a concrete state processor instance (implementing `Processor`).
    #[must_use]
    pub fn processor<Pr: Send + Sync + 'static>(mut self, processor: Pr) -> Self {
        self.registry.insert(processor);
        self
    }

    /// Registers an [`veyrheim_core::ApiResource`] type and queues its operations for resolution
    /// at [`App::build`].
    #[must_use]
    pub fn resource<R: ResolveOperations>(mut self) -> Self {
        self.resources.push(R::METADATA);
        self.binders.push(Box::new(|registry, runtime, routes| {
            let resolved = R::resolve_operations(registry)?;
            mount_resource_operations(resolved, runtime, routes);
            Ok(())
        }));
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

    /// Sets the OpenAPI 3.1 `info` metadata (title, version, description).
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

    /// Validates all provider/processor registrations across every registered resource, freezes
    /// resolved `Arc` handles into Axum route handlers, and builds the application.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::MissingBindings`] listing **every** unregistered provider or
    /// processor referenced by any operation.
    pub fn build(self) -> Result<BuiltApp, BuildError> {
        let runtime = RuntimeConfig {
            negotiation: self.negotiation,
            context_mode: self.context_mode,
        };

        let mut route_table: BTreeMap<String, MethodRouter> = BTreeMap::new();
        let mut missing: Vec<MissingBinding> = Vec::new();

        for binder in self.binders {
            if let Err(mut errs) = binder(&self.registry, runtime, &mut route_table) {
                missing.append(&mut errs);
            }
        }

        if !missing.is_empty() {
            return Err(BuildError::MissingBindings(missing));
        }

        let mut router = Router::new();
        for (path, method_router) in route_table {
            router = router.route(&path, method_router);
        }

        #[cfg(feature = "openapi")]
        let openapi = if let Some(docs_path) = self.docs_path {
            let trimmed = docs_path.trim_end_matches('/');
            let ui_path = if trimmed.is_empty() { "/docs" } else { trimmed };
            let spec_path = format!("{ui_path}.json");
            let spec = veyrheim_openapi::build_openapi(&self.openapi_info, &self.resources);
            router = mount_openapi_routes(router, ui_path, &spec_path, spec.clone());
            Some(spec)
        } else {
            None
        };

        Ok(BuiltApp {
            router,
            resources: self.resources,
            #[cfg(feature = "openapi")]
            openapi,
        })
    }
}

#[cfg(feature = "openapi")]
fn mount_openapi_routes(
    router: Router,
    ui_path: &str,
    spec_path: &str,
    spec: veyrheim_openapi::utoipa::openapi::OpenApi,
) -> Router {
    #[cfg(feature = "swagger-ui")]
    {
        // `SwaggerUi::url` serves BOTH the OpenAPI JSON at `spec_path` AND Swagger UI at `ui_path`.
        router.merge(
            utoipa_swagger_ui::SwaggerUi::new(ui_path.to_owned()).url(spec_path.to_owned(), spec),
        )
    }

    #[cfg(not(feature = "swagger-ui"))]
    {
        let _ = ui_path;
        let json_bytes = serde_json::to_vec(&spec).unwrap_or_else(|_| b"{}".to_vec());
        router.route(
            spec_path,
            axum::routing::get(move || {
                let bytes = json_bytes.clone();
                async move { ([(http::header::CONTENT_TYPE, "application/json")], bytes) }
            }),
        )
    }
}

/// Validated, ready-to-serve Veyrheim application.
pub struct BuiltApp {
    router: Router,
    resources: Vec<&'static ResourceMetadata>,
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

    /// Returns the generated OpenAPI 3.1 specification if `.docs(...)` was configured.
    #[cfg(feature = "openapi")]
    pub const fn openapi(&self) -> Option<&veyrheim_openapi::utoipa::openapi::OpenApi> {
        self.openapi.as_ref()
    }
}

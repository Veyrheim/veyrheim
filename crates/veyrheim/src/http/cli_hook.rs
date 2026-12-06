//! Compile-time [`AppManifest`] generation and `veyrheim-cli` hooks (`--veyrheim-inspect`,
//! `--veyrheim-purge-iris`) for [`BuiltApp`].

use crate::core::{
    AppManifest, CacheHeadersConfig, CacheManifest, ContainerManifest, EndpointsManifest,
    MANIFEST_ARG, MANIFEST_BEGIN_MARKER, MANIFEST_END_MARKER, MANIFEST_ENV_VAR,
    MANIFEST_FRAMED_ENV_VAR, MANIFEST_SCHEMA_VERSION, ManifestSource, OperationKind,
    PURGE_IRIS_ARG, PURGE_IRIS_ENV_VAR, ResourceManifest, RouteKind, RouteManifest,
    SecurityManifest,
};
use crate::http::app::BuiltApp;
use crate::jsonld::{ContextMode, join_prefix};

pub(crate) struct AppIntrospection {
    pub(crate) title: String,
    pub(crate) version: String,
    pub(crate) description: Option<String>,
    pub(crate) context_mode: ContextMode,
    pub(crate) allow_json_media_type_alias: bool,
    pub(crate) default_cache_headers: Option<CacheHeadersConfig>,
    pub(crate) api_prefix: String,
    pub(crate) entrypoint_path: Option<String>,
    pub(crate) hydra_docs_path: String,
    pub(crate) hydra_docs_mounted: bool,
    pub(crate) openapi_spec_path: Option<String>,
    pub(crate) swagger_ui_path: Option<String>,
    pub(crate) redoc_path: Option<String>,
    pub(crate) scalar_path: Option<String>,
    pub(crate) authenticator_type: Option<&'static str>,
    pub(crate) voter_type_names: Vec<&'static str>,
    pub(crate) state_type_names: Vec<&'static str>,
    pub(crate) instance_type_names: Vec<&'static str>,
    pub(crate) hook_type_names: Vec<&'static str>,
    pub(crate) cache_purger_type: Option<&'static str>,
}

impl BuiltApp {
    /// Builds a complete compile-time [`AppManifest`] describing this application's resources,
    /// routes, security configuration, container dependencies, Hydra documentation, and OpenAPI
    /// specification.
    ///
    /// Built lazily on demand so normal HTTP server startup incurs zero manifest allocation.
    pub fn manifest(&self) -> AppManifest {
        let info = &self.introspection;
        let context_mode = match info.context_mode {
            ContextMode::External => "external",
            ContextMode::Inline => "inline",
        };

        let mut routes = self.collect_resource_routes();
        self.collect_framework_routes(&mut routes);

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
            veyrheim_version: crate::VERSION.to_owned(),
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

    fn collect_resource_routes(&self) -> Vec<RouteManifest> {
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
        routes
    }

    fn collect_framework_routes(&self, routes: &mut Vec<RouteManifest>) {
        let info = &self.introspection;

        if let Some(entry_path) = &info.entrypoint_path {
            routes.push(framework_get_route(
                entry_path.clone(),
                "hydra_entrypoint".to_owned(),
                RouteKind::HydraEntrypoint,
                None,
                Some("Hydra API Entrypoint".to_owned()),
            ));
        }

        for (suffix, name, summary) in [
            (
                "/contexts/Entrypoint",
                "hydra_context_entrypoint",
                "JSON-LD @context for Entrypoint",
            ),
            (
                "/contexts/Error",
                "hydra_context_error",
                "JSON-LD @context for Error",
            ),
            (
                "/contexts/ConstraintViolation",
                "hydra_context_constraint_violation",
                "JSON-LD @context for ConstraintViolation",
            ),
        ] {
            routes.push(framework_get_route(
                join_prefix(&info.api_prefix, suffix),
                name.to_owned(),
                RouteKind::HydraContext,
                None,
                Some(summary.to_owned()),
            ));
        }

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

        self.collect_docs_and_schema_routes(routes);
    }

    fn collect_docs_and_schema_routes(&self, routes: &mut Vec<RouteManifest>) {
        let info = &self.introspection;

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
        for (suffix, name, summary) in [
            (
                "/schemas/HydraError.json",
                "json_schema_hydra_error",
                "JSON Schema for HydraError",
            ),
            (
                "/schemas/ConstraintViolation.json",
                "json_schema_constraint_violation",
                "JSON Schema for ConstraintViolation",
            ),
        ] {
            routes.push(framework_get_route(
                join_prefix(&info.api_prefix, suffix),
                name.to_owned(),
                RouteKind::JsonSchema,
                None,
                Some(summary.to_owned()),
            ));
        }

        for (path, name, kind, summary) in [
            (
                &info.openapi_spec_path,
                "openapi_spec",
                RouteKind::OpenApiSpec,
                "OpenAPI 3.1 JSON specification",
            ),
            (
                &info.swagger_ui_path,
                "swagger_ui",
                RouteKind::DocsUi,
                "Swagger UI",
            ),
            (&info.redoc_path, "redoc_ui", RouteKind::DocsUi, "ReDoc UI"),
            (
                &info.scalar_path,
                "scalar_ui",
                RouteKind::DocsUi,
                "Scalar UI",
            ),
        ] {
            if let Some(path) = path {
                routes.push(framework_get_route(
                    path.clone(),
                    name.to_owned(),
                    kind,
                    None,
                    Some(summary.to_owned()),
                ));
            }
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
        let mut stdout = std::io::stdout().lock();
        self.write_inspect_manifest(
            triggered,
            env_flag_enabled(MANIFEST_FRAMED_ENV_VAR),
            &mut stdout,
        )
    }

    pub(crate) fn write_inspect_manifest(
        &self,
        triggered: bool,
        framed: bool,
        out: &mut impl std::io::Write,
    ) -> std::io::Result<bool> {
        if !triggered {
            return Ok(false);
        }

        let manifest = self.manifest();
        let json = serde_json::to_string_pretty(&manifest).map_err(std::io::Error::other)?;
        if framed {
            writeln!(out, "{MANIFEST_BEGIN_MARKER}")?;
            writeln!(out, "{json}")?;
            writeln!(out, "{MANIFEST_END_MARKER}")?;
        } else {
            writeln!(out, "{json}")?;
        }
        out.flush()?;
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

        let mut stdout = std::io::stdout().lock();
        self.execute_purge_iris(&raw_iris, &mut stdout).await
    }

    pub(crate) async fn execute_purge_iris(
        &self,
        raw_iris: &str,
        out: &mut impl std::io::Write,
    ) -> std::io::Result<bool> {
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
            writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&summary).map_err(std::io::Error::other)?
            )?;
            out.flush()?;
            Ok(true)
        }

        #[cfg(not(feature = "cache"))]
        {
            let _ = (iris, out);
            Err(std::io::Error::other(
                "Cache purging requires the `cache` feature on `veyrheim`.",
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

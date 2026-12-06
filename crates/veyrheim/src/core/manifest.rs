//! Compile-time application introspection manifest (`AppManifest`) shared between compiled
//! Veyrheim applications (`veyrheim-http`) and developer tooling (`veyrheim-cli`).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::{
    CacheHeadersConfig, FilterKind, FilterMetadata, OperationKind, OperationMetadata,
    PropertyMetadata, PropertyType, RelationKind, ResourceMetadata, SortDirection,
};

/// Current schema version for serialized [`AppManifest`] payloads.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Environment variable that triggers manifest emission in `BuiltApp::handle_inspect_cli`.
pub const MANIFEST_ENV_VAR: &str = "VEYRHEIM_INSPECT";

/// Environment variable that wraps emitted manifest JSON in [`MANIFEST_BEGIN_MARKER`] /
/// [`MANIFEST_END_MARKER`] delimiters so tooling can ignore stray stdout logs.
pub const MANIFEST_FRAMED_ENV_VAR: &str = "VEYRHEIM_INSPECT_FRAMED";

/// CLI argument that triggers manifest emission in `BuiltApp::handle_inspect_cli`.
pub const MANIFEST_ARG: &str = "--veyrheim-inspect";

/// CLI argument that triggers cache IRI purging in `BuiltApp::handle_cli_hook`.
pub const PURGE_IRIS_ARG: &str = "--veyrheim-purge-iris";

/// Environment variable that triggers cache IRI purging in `BuiltApp::handle_cli_hook`.
pub const PURGE_IRIS_ENV_VAR: &str = "VEYRHEIM_PURGE_IRIS";

/// Opening delimiter emitted when [`MANIFEST_FRAMED_ENV_VAR`] is enabled.
pub const MANIFEST_BEGIN_MARKER: &str = "___VEYRHEIM_MANIFEST_BEGIN___";

/// Closing delimiter emitted when [`MANIFEST_FRAMED_ENV_VAR`] is enabled.
pub const MANIFEST_END_MARKER: &str = "___VEYRHEIM_MANIFEST_END___";

/// Origin from which an [`AppManifest`] was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestSource {
    /// Emitted directly by a compiled Veyrheim binary via `BuiltApp::handle_cli_hook`.
    AppHook,
    /// Reconstructed from a live server's OpenAPI / Hydra endpoints.
    LiveOpenApi,
    /// Inferred statically from Rust source files.
    StaticSource,
}

impl fmt::Display for ManifestSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AppHook => f.write_str("app_hook"),
            Self::LiveOpenApi => f.write_str("live_open_api"),
            Self::StaticSource => f.write_str("static_source"),
        }
    }
}

/// Classification of a mounted HTTP route in [`AppManifest::routes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteKind {
    /// Standard CRUD resource operation (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`).
    ResourceOperation,
    /// Nested subresource collection route.
    Subresource,
    /// User-defined custom HTTP operation.
    CustomOperation,
    /// Hydra API entrypoint (`GET /` or `GET /{prefix}`).
    HydraEntrypoint,
    /// Standalone JSON-LD `@context` document.
    HydraContext,
    /// Hydra `hydra:ApiDocumentation` document (`docs.jsonld`).
    HydraDocs,
    /// Standalone JSON Schema Draft 2020-12 document (`/schemas/*.json`).
    JsonSchema,
    /// OpenAPI 3.1 JSON specification (`/docs.json`).
    OpenApiSpec,
    /// Interactive documentation UI (Swagger UI, ReDoc, or Scalar).
    DocsUi,
}

impl fmt::Display for RouteKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ResourceOperation => f.write_str("resource_operation"),
            Self::Subresource => f.write_str("subresource"),
            Self::CustomOperation => f.write_str("custom_operation"),
            Self::HydraEntrypoint => f.write_str("hydra_entrypoint"),
            Self::HydraContext => f.write_str("hydra_context"),
            Self::HydraDocs => f.write_str("hydra_docs"),
            Self::JsonSchema => f.write_str("json_schema"),
            Self::OpenApiSpec => f.write_str("open_api_spec"),
            Self::DocsUi => f.write_str("docs_ui"),
        }
    }
}

/// Description of a single mounted HTTP route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteManifest {
    /// Uppercase HTTP verb (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`).
    pub method: String,
    /// Mounted URI template path.
    pub path: String,
    /// Stable route or operation identifier.
    pub name: String,
    /// Classification of the route.
    pub kind: RouteKind,
    /// Owning resource short name, if applicable.
    pub resource: Option<String>,
    /// Rust type name of the bound provider or processor, if applicable.
    pub handler: Option<String>,
    /// Effective security expression string, if any.
    pub security: Option<String>,
    /// Whether the route is marked deprecated.
    pub deprecated: bool,
    /// Default HTTP success status code.
    pub status_code: u16,
    /// Optional human-readable summary.
    pub summary: Option<String>,
}

/// Serializable representation of [`CacheHeadersConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheManifest {
    /// `Cache-Control: max-age=<seconds>`.
    pub max_age: Option<u32>,
    /// `Cache-Control: s-maxage=<seconds>`.
    pub shared_max_age: Option<u32>,
    /// `Cache-Control: stale-while-revalidate=<seconds>`.
    pub stale_while_revalidate: Option<u32>,
    /// `Cache-Control: stale-if-error=<seconds>`.
    pub stale_if_error: Option<u32>,
    /// Emits `public` when `Some(true)` or `private` when `Some(false)`.
    pub public: Option<bool>,
    /// HTTP header names emitted in `Vary`.
    pub vary: Vec<String>,
    /// Enables strong `ETag` generation and conditional `304 Not Modified` responses.
    pub etag: bool,
}

impl From<CacheHeadersConfig> for CacheManifest {
    fn from(cfg: CacheHeadersConfig) -> Self {
        Self {
            max_age: cfg.max_age,
            shared_max_age: cfg.shared_max_age,
            stale_while_revalidate: cfg.stale_while_revalidate,
            stale_if_error: cfg.stale_if_error,
            public: cfg.public,
            vary: cfg.vary.iter().map(|s| (*s).to_owned()).collect(),
            etag: cfg.etag,
        }
    }
}

/// Serializable representation of [`PropertyMetadata`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyManifest {
    /// Rust struct field identifier.
    pub name: String,
    /// Serialized JSON property key.
    pub serialized_name: String,
    /// Rust type expression as a string.
    pub rust_type: String,
    /// Inferred schema primitive classification.
    pub property_type: String,
    /// Optional JSON-LD property IRI.
    pub iri: Option<String>,
    /// Included in read DTO serialization.
    pub readable: bool,
    /// Accepted in write and merge-patch DTO deserialization.
    pub writable: bool,
    /// Marks the resource identifier field.
    pub identifier: bool,
    /// Whether the property must be present on `POST`/`PUT` writes.
    pub required: bool,
    /// Whether `null` is a valid value (`Option<T>`).
    pub nullable: bool,
    /// Whether this property can be used in `?order[...]`.
    pub sortable: bool,
    /// Relation descriptor (`iri:<Target>` or `embedded:<Target>`), if any.
    pub relation: Option<String>,
    /// Named normalization groups including this field.
    pub read_groups: Vec<String>,
    /// Named denormalization groups including this field.
    pub write_groups: Vec<String>,
    /// Optional property-level security expression string.
    pub security: Option<String>,
}

impl From<&PropertyMetadata> for PropertyManifest {
    fn from(prop: &PropertyMetadata) -> Self {
        Self {
            name: prop.name.to_owned(),
            serialized_name: prop.serialized_name.to_owned(),
            rust_type: prop.rust_type.to_owned(),
            property_type: property_type_name(prop.property_type).to_owned(),
            iri: prop.iri.map(ToOwned::to_owned),
            readable: prop.readable,
            writable: prop.writable,
            identifier: prop.identifier,
            required: prop.required,
            nullable: prop.nullable,
            sortable: prop.sortable,
            relation: relation_label(prop.relation),
            read_groups: prop.read_groups.iter().map(|g| (*g).to_owned()).collect(),
            write_groups: prop.write_groups.iter().map(|g| (*g).to_owned()).collect(),
            security: prop.security.map(ToString::to_string),
        }
    }
}

/// Serializable representation of [`FilterMetadata`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterManifest {
    /// Query parameter variable name.
    pub variable: String,
    /// Associated API property name.
    pub property: String,
    /// Filter classification string.
    pub kind: String,
    /// Whether the filter variable is required.
    pub required: bool,
}

impl From<&FilterMetadata> for FilterManifest {
    fn from(filter: &FilterMetadata) -> Self {
        Self {
            variable: filter.variable.to_owned(),
            property: filter.property.to_owned(),
            kind: filter_kind_name(filter.kind),
            required: filter.required,
        }
    }
}

/// Serializable representation of [`OperationMetadata`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationManifest {
    /// Stable operation identifier.
    pub name: String,
    /// Operation kind string (`get`, `get_collection`, `post`, `put`, `patch`, `delete`, `custom`).
    pub kind: String,
    /// Uppercase HTTP verb.
    pub method: String,
    /// Route URI template.
    pub uri_template: String,
    /// Default HTTP success status code.
    pub status_code: u16,
    /// Rust type name of the declared provider, if any.
    pub provider_type: Option<String>,
    /// Rust type name of the declared processor, if any.
    pub processor_type: Option<String>,
    /// Optional human-readable summary.
    pub summary: Option<String>,
    /// Whether the operation is marked deprecated.
    pub deprecated: bool,
    /// Optional human-readable deprecation reason.
    pub deprecation_reason: Option<String>,
    /// Optional RFC 8594 `Sunset` HTTP-date header value.
    pub sunset: Option<String>,
    /// Whether this operation is a subresource route.
    pub is_subresource: bool,
    /// Whether this operation dispatches asynchronously via `messenger`.
    pub messenger: bool,
    /// Optional pre-execution / post-read security expression string.
    pub security: Option<String>,
    /// Optional post-denormalization security expression string.
    pub security_post_denormalize: Option<String>,
    /// Optional operation-level HTTP caching directives.
    pub cache_headers: Option<CacheManifest>,
}

impl From<&OperationMetadata> for OperationManifest {
    fn from(op: &OperationMetadata) -> Self {
        Self {
            name: op.name.to_owned(),
            kind: operation_kind_name(op.kind).to_owned(),
            method: op.method.as_str().to_owned(),
            uri_template: op.uri_template.to_owned(),
            status_code: op.status_code.as_u16(),
            provider_type: op.provider_type.map(ToOwned::to_owned),
            processor_type: op.processor_type.map(ToOwned::to_owned),
            summary: op.summary.map(ToOwned::to_owned),
            deprecated: op.deprecated,
            deprecation_reason: op.deprecation_reason.map(ToOwned::to_owned),
            sunset: op.sunset.map(ToOwned::to_owned),
            is_subresource: op.is_subresource,
            messenger: op.messenger,
            security: op.security.map(ToString::to_string),
            security_post_denormalize: op.security_post_denormalize.map(ToString::to_string),
            cache_headers: op.cache_headers.map(CacheManifest::from),
        }
    }
}

/// Serializable representation of [`ResourceMetadata`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceManifest {
    /// Short public resource name (for example `"Book"`).
    pub short_name: String,
    /// Fully qualified Rust type name.
    pub rust_type_name: String,
    /// Collection base path (for example `"/api/books"`).
    pub base_path: String,
    /// Explicit JSON-LD `@type` IRIs.
    pub jsonld_types: Vec<String>,
    /// Optional resource description.
    pub description: Option<String>,
    /// Declared resource properties in declaration order.
    pub properties: Vec<PropertyManifest>,
    /// Declared resource operations in declaration order.
    pub operations: Vec<OperationManifest>,
    /// Query filters advertised in `hydra:search` and OpenAPI.
    pub filters: Vec<FilterManifest>,
    /// Resource default ordering `(property, direction)`.
    pub default_order: Vec<(String, String)>,
    /// Whether `?properties[]=...` sparse fieldsets are enabled.
    pub property_filter_enabled: bool,
    /// Optional maximum embedding depth for nested resources.
    pub max_depth: Option<usize>,
    /// Default number of items returned per page.
    pub items_per_page: u64,
    /// Upper bound enforced when `client_items_per_page` is enabled.
    pub max_items_per_page: u64,
    /// Whether clients may specify `?itemsPerPage=N`.
    pub client_items_per_page: bool,
    /// Whether cursor-based pagination is enabled.
    pub cursor_pagination: bool,
    /// Optional default resource-level security expression string.
    pub security: Option<String>,
    /// Optional resource-level HTTP caching directives.
    pub cache_headers: Option<CacheManifest>,
}

impl From<&ResourceMetadata> for ResourceManifest {
    fn from(meta: &ResourceMetadata) -> Self {
        Self {
            short_name: meta.short_name.to_owned(),
            rust_type_name: meta.rust_type_name.to_owned(),
            base_path: meta.base_path.to_owned(),
            jsonld_types: meta.jsonld_types.iter().map(|t| (*t).to_owned()).collect(),
            description: meta.description.map(ToOwned::to_owned),
            properties: meta.properties.iter().map(PropertyManifest::from).collect(),
            operations: meta
                .operations
                .iter()
                .map(OperationManifest::from)
                .collect(),
            filters: meta.filters.iter().map(FilterManifest::from).collect(),
            default_order: meta
                .default_order
                .iter()
                .map(|(field, dir)| ((*field).to_owned(), sort_direction_name(*dir).to_owned()))
                .collect(),
            property_filter_enabled: meta.property_filter_enabled,
            max_depth: meta.max_depth,
            items_per_page: meta.pagination.items_per_page,
            max_items_per_page: meta.pagination.max_items_per_page,
            client_items_per_page: meta.pagination.client_items_per_page,
            cursor_pagination: meta.pagination.cursor,
            security: meta.security.map(ToString::to_string),
            cache_headers: meta.cache_headers.map(CacheManifest::from),
        }
    }
}

/// Configured authentication and authorization components.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityManifest {
    /// Rust type name of the registered [`crate::core::Authenticator`], if any.
    pub authenticator: Option<String>,
    /// Rust type names of registered [`crate::core::SecurityVoter`]s in registration order.
    pub voters: Vec<String>,
}

/// Registered application state, providers/processors, lifecycle hooks, and cache purger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerManifest {
    /// Rust type names of shared state dependencies registered via `App::state`.
    pub states: Vec<String>,
    /// Rust type names of explicit provider/processor instances registered via `App::provider` /
    /// `App::processor`.
    pub instances: Vec<String>,
    /// Rust type names of [`crate::core::LifecycleHook`]s registered via `App::hook`.
    pub hooks: Vec<String>,
    /// Rust type name of the registered HTTP cache purger, if any.
    pub cache_purger: Option<String>,
}

/// Mounted framework-level discovery and documentation endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointsManifest {
    /// Configured API route prefix (empty string when mounted at root).
    pub api_prefix: String,
    /// Mounted Hydra Entrypoint path, or `None` when disabled.
    pub entrypoint: Option<String>,
    /// Mounted `hydra:ApiDocumentation` path.
    pub hydra_docs: String,
    /// Mounted OpenAPI 3.1 JSON specification path, if enabled.
    pub openapi_spec: Option<String>,
    /// Mounted Swagger UI path, if enabled.
    pub swagger_ui: Option<String>,
    /// Mounted ReDoc UI path, if enabled.
    pub redoc: Option<String>,
    /// Mounted Scalar UI path, if enabled.
    pub scalar: Option<String>,
}

/// Complete compile-time introspection snapshot of a Veyrheim application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppManifest {
    /// Schema version (always [`MANIFEST_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Origin from which this manifest was obtained.
    pub source: ManifestSource,
    /// Version of the `veyrheim-core` crate that produced this manifest.
    pub veyrheim_version: String,
    /// Application title (from OpenAPI/Hydra metadata).
    pub title: String,
    /// Application version string.
    pub version: String,
    /// Optional application description.
    pub description: Option<String>,
    /// JSON-LD `@context` emission mode (`"external"` or `"inline"`).
    pub context_mode: String,
    /// Whether `application/json` is accepted as a compatibility alias for `application/ld+json`.
    pub allow_json_media_type_alias: bool,
    /// Global default HTTP caching directives, if configured.
    pub default_cache_headers: Option<CacheManifest>,
    /// Mounted framework endpoints.
    pub endpoints: EndpointsManifest,
    /// Configured authentication and authorization components.
    pub security: SecurityManifest,
    /// Registered container dependencies, hooks, and cache purger.
    pub container: ContainerManifest,
    /// Registered API resources in registration order.
    pub resources: Vec<ResourceManifest>,
    /// Complete table of mounted HTTP routes.
    pub routes: Vec<RouteManifest>,
    /// Generated `hydra:ApiDocumentation` JSON-LD document, if available.
    pub hydra_docs: Option<Value>,
    /// Generated OpenAPI 3.1 specification as JSON, if enabled.
    pub openapi: Option<Value>,
}

impl AppManifest {
    /// Extracts and deserializes an [`AppManifest`] from raw process stdout.
    ///
    /// If [`MANIFEST_BEGIN_MARKER`] and [`MANIFEST_END_MARKER`] are present, only the slice
    /// between them is parsed so earlier log lines are ignored cleanly. Otherwise the trimmed
    /// input is parsed directly as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`serde_json::Error`] if the extracted payload is not valid [`AppManifest`] JSON.
    pub fn extract_from_output(output: &str) -> Result<Self, serde_json::Error> {
        let json_slice = if let Some(start) = output.find(MANIFEST_BEGIN_MARKER) {
            let after_begin = &output[start + MANIFEST_BEGIN_MARKER.len()..];
            if let Some(end) = after_begin.find(MANIFEST_END_MARKER) {
                after_begin[..end].trim()
            } else {
                after_begin.trim()
            }
        } else {
            output.trim()
        };
        serde_json::from_str(json_slice)
    }
}

const fn property_type_name(ty: PropertyType) -> &'static str {
    match ty {
        PropertyType::String => "string",
        PropertyType::Integer => "integer",
        PropertyType::Number => "number",
        PropertyType::Boolean => "boolean",
        PropertyType::DateTime => "date_time",
        PropertyType::Decimal => "decimal",
        PropertyType::Uuid => "uuid",
        PropertyType::Iri => "iri",
        PropertyType::Array => "array",
        PropertyType::Object => "object",
    }
}

fn relation_label(relation: RelationKind) -> Option<String> {
    match relation {
        RelationKind::None => None,
        RelationKind::Iri { target } => Some(format!("iri:{target}")),
        RelationKind::Embedded { target, max_depth } => match max_depth {
            Some(depth) => Some(format!("embedded:{target}(max_depth={depth})")),
            None => Some(format!("embedded:{target}")),
        },
    }
}

fn filter_kind_name(kind: FilterKind) -> String {
    match kind {
        FilterKind::Search {
            strategy,
            case_insensitive,
        } => {
            let strat = format!("{strategy:?}").to_ascii_lowercase();
            if case_insensitive {
                format!("search({strat}, case_insensitive)")
            } else {
                format!("search({strat})")
            }
        }
        FilterKind::Exact => "exact".to_owned(),
        FilterKind::Range => "range".to_owned(),
        FilterKind::Date { .. } => "date".to_owned(),
        FilterKind::Boolean => "boolean".to_owned(),
        FilterKind::Numeric => "numeric".to_owned(),
        FilterKind::Exists => "exists".to_owned(),
        FilterKind::Order => "order".to_owned(),
        FilterKind::Property => "property".to_owned(),
        FilterKind::Custom => "custom".to_owned(),
    }
}

const fn operation_kind_name(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Get => "get",
        OperationKind::GetCollection => "get_collection",
        OperationKind::Post => "post",
        OperationKind::Put => "put",
        OperationKind::Patch => "patch",
        OperationKind::Delete => "delete",
        OperationKind::Custom => "custom",
    }
}

const fn sort_direction_name(dir: SortDirection) -> &'static str {
    match dir {
        SortDirection::Asc => "asc",
        SortDirection::Desc => "desc",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest() -> AppManifest {
        AppManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            source: ManifestSource::AppHook,
            veyrheim_version: crate::core::VERSION.to_owned(),
            title: "Sample API".to_owned(),
            version: "1.0.0".to_owned(),
            description: Some("Test app".to_owned()),
            context_mode: "external".to_owned(),
            allow_json_media_type_alias: false,
            default_cache_headers: Some(CacheManifest::from(CacheHeadersConfig::DEFAULT)),
            endpoints: EndpointsManifest {
                api_prefix: "/api".to_owned(),
                entrypoint: Some("/api".to_owned()),
                hydra_docs: "/api/docs.jsonld".to_owned(),
                openapi_spec: Some("/api/docs.json".to_owned()),
                swagger_ui: Some("/api/docs".to_owned()),
                redoc: None,
                scalar: None,
            },
            security: SecurityManifest {
                authenticator: Some("app::JwtAuthenticator".to_owned()),
                voters: vec!["app::OwnerVoter".to_owned()],
            },
            container: ContainerManifest {
                states: vec!["sea_orm::DatabaseConnection".to_owned()],
                instances: vec![],
                hooks: vec!["app::TracingHook".to_owned()],
                cache_purger: Some("crate::cache::InMemoryCachePurger".to_owned()),
            },
            resources: vec![],
            routes: vec![RouteManifest {
                method: "GET".to_owned(),
                path: "/api".to_owned(),
                name: "hydra_entrypoint".to_owned(),
                kind: RouteKind::HydraEntrypoint,
                resource: None,
                handler: None,
                security: None,
                deprecated: false,
                status_code: 200,
                summary: Some("Hydra API Entrypoint".to_owned()),
            }],
            hydra_docs: Some(serde_json::json!({"@type": "hydra:ApiDocumentation"})),
            openapi: None,
        }
    }

    #[test]
    fn manifest_round_trips_and_extracts_from_framed_output() {
        let manifest = sample_manifest();
        let json = serde_json::to_string_pretty(&manifest).expect("serialize manifest");

        let parsed_plain = AppManifest::extract_from_output(&json).expect("parse plain JSON");
        assert_eq!(parsed_plain, manifest);

        let noisy_output = format!(
            "2026-12-05T10:00:00Z INFO starting up\n{MANIFEST_BEGIN_MARKER}\n{json}\n{MANIFEST_END_MARKER}\ntrailing log line\n"
        );
        let parsed_framed =
            AppManifest::extract_from_output(&noisy_output).expect("parse framed JSON");
        assert_eq!(parsed_framed, manifest);
    }

    #[test]
    fn manifest_display_and_extraction_edge_cases() {
        assert_eq!(ManifestSource::AppHook.to_string(), "app_hook");
        assert_eq!(ManifestSource::LiveOpenApi.to_string(), "live_open_api");
        assert_eq!(ManifestSource::StaticSource.to_string(), "static_source");

        for (kind, expected) in [
            (RouteKind::ResourceOperation, "resource_operation"),
            (RouteKind::Subresource, "subresource"),
            (RouteKind::CustomOperation, "custom_operation"),
            (RouteKind::HydraEntrypoint, "hydra_entrypoint"),
            (RouteKind::HydraContext, "hydra_context"),
            (RouteKind::HydraDocs, "hydra_docs"),
            (RouteKind::JsonSchema, "json_schema"),
            (RouteKind::OpenApiSpec, "open_api_spec"),
            (RouteKind::DocsUi, "docs_ui"),
        ] {
            assert_eq!(kind.to_string(), expected);
        }

        let manifest = sample_manifest();
        let json = serde_json::to_string(&manifest).unwrap();
        let begin_only = format!("prefix\n{MANIFEST_BEGIN_MARKER}\n{json}\n");
        assert_eq!(
            AppManifest::extract_from_output(&begin_only).unwrap(),
            manifest
        );

        assert!(AppManifest::extract_from_output("").is_err());
        assert!(AppManifest::extract_from_output("not json").is_err());
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn resource_manifest_converts_all_property_filter_and_operation_variants() {
        use crate::core::{DateNullManagement, HttpMethod, SearchStrategy, StatusCode};

        static PROPS: &[PropertyMetadata] = &[
            PropertyMetadata {
                name: "author",
                serialized_name: "author",
                rust_type: "Iri<Author>",
                property_type: PropertyType::Iri,
                iri: Some("https://schema.org/author"),
                readable: true,
                writable: true,
                identifier: false,
                required: true,
                nullable: false,
                sortable: false,
                relation: RelationKind::Iri { target: "Author" },
                read_groups: &["book:read"],
                write_groups: &["book:write"],
                security: None,
                description: None,
                example: None,
            },
            PropertyMetadata {
                name: "publisher",
                serialized_name: "publisher",
                rust_type: "Embedded<Publisher>",
                property_type: PropertyType::Object,
                iri: None,
                readable: true,
                writable: false,
                identifier: false,
                required: false,
                nullable: true,
                sortable: false,
                relation: RelationKind::Embedded {
                    target: "Publisher",
                    max_depth: Some(2),
                },
                read_groups: &[],
                write_groups: &[],
                security: None,
                description: None,
                example: None,
            },
        ];
        static FILTERS: &[FilterMetadata] = &[
            FilterMetadata {
                variable: "title",
                property: "title",
                kind: FilterKind::Search {
                    strategy: SearchStrategy::Partial,
                    case_insensitive: true,
                },
                required: false,
            },
            FilterMetadata {
                variable: "price",
                property: "price",
                kind: FilterKind::Range,
                required: false,
            },
            FilterMetadata {
                variable: "published_at",
                property: "published_at",
                kind: FilterKind::Date {
                    null_management: DateNullManagement::ExcludeNull,
                },
                required: false,
            },
            FilterMetadata {
                variable: "active",
                property: "active",
                kind: FilterKind::Boolean,
                required: false,
            },
        ];
        static OPS: &[OperationMetadata] = &[OperationMetadata {
            name: "book_get",
            kind: OperationKind::Get,
            method: HttpMethod::Get,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: Some("BookProvider"),
            processor_type: None,
            summary: Some("Get a book"),
            description: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            tag: None,
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: None,
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            validation_groups: &[],
            messenger: false,
            cache_headers: Some(CacheHeadersConfig::DEFAULT),
        }];

        let meta = ResourceMetadata {
            short_name: "Book",
            rust_type_name: "Book",
            base_path: "/books",
            jsonld_types: &["https://schema.org/Book"],
            description: Some("Books"),
            tag: None,
            properties: PROPS,
            operations: OPS,
            pagination: crate::core::PaginationConfig::DEFAULT,
            filters: FILTERS,
            default_order: &[
                ("title", SortDirection::Asc),
                ("price", SortDirection::Desc),
            ],
            property_filter_enabled: true,
            max_depth: Some(3),
            security: None,
            cache_headers: Some(CacheHeadersConfig::DEFAULT),
        };

        let rm = ResourceManifest::from(&meta);
        assert_eq!(rm.properties[0].relation.as_deref(), Some("iri:Author"));
        assert_eq!(
            rm.properties[1].relation.as_deref(),
            Some("embedded:Publisher(max_depth=2)")
        );
        assert_eq!(rm.filters[0].kind, "search(partial, case_insensitive)");
        assert_eq!(rm.filters[1].kind, "range");
        assert_eq!(rm.filters[2].kind, "date");
        assert_eq!(rm.filters[3].kind, "boolean");
        assert_eq!(rm.operations[0].kind, "get");
        assert_eq!(
            rm.default_order,
            vec![
                ("title".to_owned(), "asc".to_owned()),
                ("price".to_owned(), "desc".to_owned()),
            ]
        );
    }
}

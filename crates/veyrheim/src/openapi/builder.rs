//! Programmatic OpenAPI 3.1 document generation from static [`ResourceMetadata`].

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use crate::core::{
    DtoSchemaMetadata, FilterKind, FilterMetadata, HttpMethod, OperationDtoSchemas, OperationKind,
    OperationMetadata, PropertyMetadata, PropertyType, RelationKind, ResourceMetadata,
    SchemaFieldMetadata, SecurityExpr, StatusCode, UriVariableMetadata,
};
use crate::jsonld::{
    HYDRA_API_DOCS_LINK_REL, JSONLD_MEDIA_TYPE, MERGE_PATCH_MEDIA_TYPE, entrypoint_property_name,
    join_prefix, normalize_prefix,
};
use serde_json::{Value, json};
use utoipa::openapi::extensions::ExtensionsBuilder;
use utoipa::openapi::external_docs::ExternalDocsBuilder;
use utoipa::openapi::header::HeaderBuilder;
use utoipa::openapi::info::{Contact, ContactBuilder, License, LicenseBuilder};
use utoipa::openapi::path::{
    HttpMethod as UtoipaMethod, OperationBuilder, Parameter, ParameterBuilder, ParameterIn,
    PathItem, PathsBuilder,
};
use utoipa::openapi::request_body::RequestBodyBuilder;
use utoipa::openapi::response::{ResponseBuilder, ResponsesBuilder};
use utoipa::openapi::schema::{
    ArrayBuilder, ComponentsBuilder, KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type,
};
use utoipa::openapi::security::{
    ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityRequirement, SecurityScheme,
};
use utoipa::openapi::server::{Server, ServerBuilder};
use utoipa::openapi::tag::{Tag, TagBuilder};
use utoipa::openapi::{
    Content, Deprecated, ExternalDocs, InfoBuilder, OpenApi, OpenApiBuilder, OpenApiVersion, Ref,
    RefOr, Required, Schema,
};

/// Brand logo metadata serialized as OpenAPI `info.x-logo` (rendered by ReDoc and Scalar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApiLogo {
    /// Absolute URL to the logo image.
    pub url: String,
    /// Optional accessible alternative text.
    pub alt_text: Option<String>,
}

/// Sidebar tag group serialized as top-level OpenAPI `x-tagGroups` (rendered by ReDoc and Scalar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApiTagGroup {
    /// Group heading displayed in documentation sidebars.
    pub name: String,
    /// Ordered OpenAPI tag names belonging to this group.
    pub tags: Vec<String>,
}

/// Metadata placed in the top-level OpenAPI `info` object, together with optional security scheme
/// definitions registered in `components.securitySchemes`.
///
/// # Examples
///
/// ```
/// use veyrheim::openapi::OpenApiInfo;
///
/// let info = OpenApiInfo::new("Bookstore API", "1.0.0")
///     .with_description("JSON-LD / Hydra API powered by Veyrheim")
///     .with_bearer_jwt_auth("bearerAuth");
/// assert_eq!(info.title, "Bookstore API");
/// assert_eq!(info.version, "1.0.0");
/// assert_eq!(info.security_schemes.len(), 1);
/// ```
#[derive(Clone)]
pub struct OpenApiInfo {
    /// API title shown in documentation UIs.
    pub title: String,
    /// API version string.
    pub version: String,
    /// Optional Markdown API description.
    pub description: Option<String>,
    /// Optional URL to the API terms of service.
    pub terms_of_service: Option<String>,
    /// Optional API contact information.
    pub contact: Option<Contact>,
    /// Optional API license metadata.
    pub license: Option<License>,
    /// Target API server entries rendered in OpenAPI `servers`.
    pub servers: Vec<Server>,
    /// Ordered top-level tag definitions with descriptions.
    pub tags: Vec<Tag>,
    /// Optional external documentation link.
    pub external_docs: Option<ExternalDocs>,
    /// Security schemes emitted under `components.securitySchemes`.
    pub security_schemes: Vec<(String, SecurityScheme)>,
    /// Optional API route prefix (for example `"/api"`) applied to Entrypoint and `@context` examples.
    pub api_prefix: String,
    /// Hydra Entrypoint path documented in OpenAPI (defaults to `"/"`, or `api_prefix` when set).
    pub entrypoint_path: String,
    /// Tag name assigned to the Hydra Entrypoint operation (defaults to `"Entrypoint"`).
    pub entrypoint_tag: String,
    /// Whether to document the Hydra Entrypoint operation in OpenAPI (defaults to `false`).
    pub include_entrypoint: bool,
    /// Optional brand logo emitted as `info.x-logo`.
    pub logo: Option<OpenApiLogo>,
    /// Optional tag groups emitted as top-level `x-tagGroups`.
    pub tag_groups: Vec<OpenApiTagGroup>,
}

impl fmt::Debug for OpenApiInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme_names: Vec<&str> = self
            .security_schemes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        f.debug_struct("OpenApiInfo")
            .field("title", &self.title)
            .field("version", &self.version)
            .field("description", &self.description)
            .field("terms_of_service", &self.terms_of_service)
            .field("has_contact", &self.contact.is_some())
            .field("has_license", &self.license.is_some())
            .field("servers_count", &self.servers.len())
            .field("tags_count", &self.tags.len())
            .field("has_external_docs", &self.external_docs.is_some())
            .field("api_prefix", &self.api_prefix)
            .field("entrypoint_path", &self.entrypoint_path)
            .field("entrypoint_tag", &self.entrypoint_tag)
            .field("include_entrypoint", &self.include_entrypoint)
            .field("security_schemes", &scheme_names)
            .field("logo", &self.logo)
            .field("tag_groups", &self.tag_groups)
            .finish()
    }
}

impl OpenApiInfo {
    /// Creates a new [`OpenApiInfo`] with a title and version.
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            description: None,
            terms_of_service: None,
            contact: None,
            license: None,
            servers: Vec::new(),
            tags: Vec::new(),
            external_docs: None,
            security_schemes: Vec::new(),
            api_prefix: String::new(),
            entrypoint_path: "/".to_owned(),
            entrypoint_tag: "Entrypoint".to_owned(),
            include_entrypoint: false,
            logo: None,
            tag_groups: Vec::new(),
        }
    }

    /// Sets an API route prefix (for example `"/api"`), updating `@context` examples and moving
    /// the documented Hydra Entrypoint to that prefix when it is still `"/"`.
    #[must_use]
    pub fn with_api_prefix(mut self, prefix: impl Into<String>) -> Self {
        let norm = normalize_prefix(&prefix.into());
        if self.entrypoint_path == "/" && !norm.is_empty() {
            self.entrypoint_path.clone_from(&norm);
        }
        self.api_prefix = norm;
        self
    }

    /// Overrides the documented Hydra Entrypoint path (for example `"/api"`).
    #[must_use]
    pub fn with_entrypoint_path(mut self, path: impl Into<String>) -> Self {
        self.entrypoint_path = path.into();
        self
    }

    /// Overrides the OpenAPI tag used for the Hydra Entrypoint operation (defaults to
    /// `"Entrypoint"`).
    #[must_use]
    pub fn with_entrypoint_tag(mut self, tag: impl Into<String>) -> Self {
        self.entrypoint_tag = tag.into();
        self
    }

    /// Includes the Hydra Entrypoint operation and `HydraEntrypoint` schema in the generated
    /// OpenAPI specification.
    #[must_use]
    pub const fn with_entrypoint(mut self) -> Self {
        self.include_entrypoint = true;
        self
    }

    /// Hides the Hydra Entrypoint operation from the generated OpenAPI specification.
    #[must_use]
    pub const fn hide_entrypoint(mut self) -> Self {
        self.include_entrypoint = false;
        self
    }

    /// Sets the optional OpenAPI description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the optional URL pointing to the API terms of service.
    #[must_use]
    pub fn with_terms_of_service(mut self, url: impl Into<String>) -> Self {
        self.terms_of_service = Some(url.into());
        self
    }

    /// Sets the OpenAPI `info.contact` metadata.
    #[must_use]
    pub fn with_contact(
        mut self,
        name: Option<impl Into<String>>,
        url: Option<impl Into<String>>,
        email: Option<impl Into<String>>,
    ) -> Self {
        let mut builder = ContactBuilder::new();
        if let Some(n) = name {
            builder = builder.name(Some(n.into()));
        }
        if let Some(u) = url {
            builder = builder.url(Some(u.into()));
        }
        if let Some(e) = email {
            builder = builder.email(Some(e.into()));
        }
        self.contact = Some(builder.build());
        self
    }

    /// Sets the OpenAPI `info.license` metadata.
    #[must_use]
    pub fn with_license(mut self, name: impl Into<String>, url: Option<impl Into<String>>) -> Self {
        let mut builder = LicenseBuilder::new().name(name.into());
        if let Some(u) = url {
            builder = builder.url(Some(u.into()));
        }
        self.license = Some(builder.build());
        self
    }

    /// Appends a target server entry to OpenAPI `servers`.
    #[must_use]
    pub fn with_server(
        mut self,
        url: impl Into<String>,
        description: Option<impl Into<String>>,
    ) -> Self {
        let mut builder = ServerBuilder::new().url(url.into());
        if let Some(desc) = description {
            builder = builder.description(Some(desc.into()));
        }
        self.servers.push(builder.build());
        self
    }

    /// Appends a top-level OpenAPI `tag` with an optional Markdown description.
    #[must_use]
    pub fn with_tag(
        mut self,
        name: impl Into<String>,
        description: Option<impl Into<String>>,
    ) -> Self {
        let mut builder = TagBuilder::new().name(name.into());
        if let Some(desc) = description {
            builder = builder.description(Some(desc.into()));
        }
        self.tags.push(builder.build());
        self
    }

    /// Sets top-level `externalDocs` metadata on the OpenAPI document.
    #[must_use]
    pub fn with_external_docs(
        mut self,
        url: impl Into<String>,
        description: Option<impl Into<String>>,
    ) -> Self {
        let mut builder = ExternalDocsBuilder::new().url(url.into());
        if let Some(desc) = description {
            builder = builder.description(Some(desc.into()));
        }
        self.external_docs = Some(builder.build());
        self
    }

    /// Registers an arbitrary OpenAPI 3.1 [`SecurityScheme`] in `components.securitySchemes`.
    #[must_use]
    pub fn with_security_scheme(mut self, name: impl Into<String>, scheme: SecurityScheme) -> Self {
        self.security_schemes.push((name.into(), scheme));
        self
    }

    /// Registers a standard HTTP Bearer JWT security scheme (for example `"bearerAuth"`).
    #[must_use]
    pub fn with_bearer_jwt_auth(self, name: impl Into<String>) -> Self {
        let scheme = SecurityScheme::Http(
            HttpBuilder::new()
                .scheme(HttpAuthScheme::Bearer)
                .bearer_format("JWT")
                .build(),
        );
        self.with_security_scheme(name, scheme)
    }

    /// Registers an HTTP header API key security scheme (for example `"apiKey"`, `"X-API-Key"`).
    #[must_use]
    pub fn with_api_key_header(
        self,
        name: impl Into<String>,
        header_name: impl Into<String>,
    ) -> Self {
        let scheme = SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new(header_name)));
        self.with_security_scheme(name, scheme)
    }

    /// Sets the `info.x-logo` vendor extension rendered in ReDoc and Scalar.
    #[must_use]
    pub fn with_logo(
        mut self,
        url: impl Into<String>,
        alt_text: Option<impl Into<String>>,
    ) -> Self {
        self.logo = Some(OpenApiLogo {
            url: url.into(),
            alt_text: alt_text.map(Into::into),
        });
        self
    }

    /// Appends a sidebar tag group emitted under top-level `x-tagGroups`.
    #[must_use]
    pub fn with_tag_group(
        mut self,
        name: impl Into<String>,
        tags: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.tag_groups.push(OpenApiTagGroup {
            name: name.into(),
            tags: tags.into_iter().map(Into::into).collect(),
        });
        self
    }
}

impl Default for OpenApiInfo {
    fn default() -> Self {
        Self::new("Veyrheim API", "0.1.0")
    }
}

/// Builds a complete OpenAPI 3.1 document from a slice of compile-time [`ResourceMetadata`]
/// descriptors.
///
/// Generates JSON-LD schemas (`{ShortName}.jsonld`, `{ShortName}Write`, `{ShortName}Patch`,
/// `HydraCollection.{ShortName}`, `HydraPartialCollectionView`, `HydraIriTemplate`,
/// `HydraIriTemplateMapping`, `HydraError`, and `HydraConstraintViolation`), and path items with
/// deprecation/sunset metadata, filter/pagination query parameters, security requirements, and
/// response headers.
///
/// The Hydra Entrypoint (`GET /` and `HydraEntrypoint`) is omitted by default unless enabled via
/// [`OpenApiInfo::with_entrypoint`].
pub fn build_openapi(info: &OpenApiInfo, resources: &[&'static ResourceMetadata]) -> OpenApi {
    build_openapi_with_schemas(info, resources, &[])
}

/// Builds a complete OpenAPI 3.1 document from [`ResourceMetadata`] descriptors and per-operation
/// [`OperationDtoSchemas`] bindings produced by `#[derive(ApiDto)]`.
pub fn build_openapi_with_schemas(
    info: &OpenApiInfo,
    resources: &[&'static ResourceMetadata],
    dto_schemas: &[OperationDtoSchemas],
) -> OpenApi {
    let info_obj = build_info_object(info);
    let known_resources: HashSet<&str> = resources.iter().map(|r| r.short_name).collect();
    let dto_map: BTreeMap<&str, OperationDtoSchemas> = dto_schemas
        .iter()
        .copied()
        .map(|entry| (entry.operation_name, entry))
        .collect();
    let scheme_names: Vec<&str> = info
        .security_schemes
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();

    let mut components = build_base_components(info, resources, dto_schemas);
    let mut paths = PathsBuilder::new();
    if info.include_entrypoint {
        paths = paths.path(
            &info.entrypoint_path,
            PathItem::new(
                UtoipaMethod::Get,
                build_entrypoint_operation(&info.entrypoint_tag),
            ),
        );
    }

    let build_ctx = OpenApiBuildCtx {
        known_resources: &known_resources,
        dto_map: &dto_map,
        scheme_names: &scheme_names,
        api_prefix: &info.api_prefix,
    };
    let mut registered_group_schemas: HashSet<String> = HashSet::new();
    for resource in resources {
        (components, paths) = register_resource_schemas_and_paths(
            components,
            paths,
            resource,
            &build_ctx,
            &mut registered_group_schemas,
        );
    }

    let mut doc = OpenApiBuilder::new()
        .openapi(OpenApiVersion::Version31)
        .info(info_obj)
        .paths(paths.build())
        .components(Some(components.build()));

    if !info.servers.is_empty() {
        doc = doc.servers(Some(info.servers.clone()));
    }
    if !info.tags.is_empty() {
        doc = doc.tags(Some(info.tags.clone()));
    }
    if let Some(ext) = &info.external_docs {
        doc = doc.external_docs(Some(ext.clone()));
    }

    let mut built = doc.build();
    if let Some(logo) = &info.logo {
        let mut logo_obj = serde_json::Map::new();
        logo_obj.insert("url".to_owned(), Value::String(logo.url.clone()));
        if let Some(alt) = &logo.alt_text {
            logo_obj.insert("altText".to_owned(), Value::String(alt.clone()));
        }
        built.info.extensions = Some(
            ExtensionsBuilder::new()
                .add("x-logo", Value::Object(logo_obj))
                .build(),
        );
    }
    if !info.tag_groups.is_empty() {
        let groups: Vec<Value> = info
            .tag_groups
            .iter()
            .map(|g| json!({ "name": g.name, "tags": g.tags }))
            .collect();
        built.extensions = Some(
            ExtensionsBuilder::new()
                .add("x-tagGroups", Value::Array(groups))
                .build(),
        );
    }

    built
}

/// Registers a standard `GET <path>` readiness endpoint and `HealthStatus` component schema on
/// `doc`.
pub fn register_health_endpoint(
    doc: &mut OpenApi,
    path: &str,
    service: &str,
    version: &str,
    tag: &str,
) {
    let health_schema = Schema::Object(
        ObjectBuilder::new()
            .description(Some("Service health status payload."))
            .property(
                "status",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["ok"]),
            )
            .property(
                "service",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples([service]),
            )
            .property(
                "version",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples([version]),
            )
            .required("status")
            .required("service")
            .required("version")
            .build(),
    );

    if let Some(components) = doc.components.as_mut() {
        components
            .schemas
            .insert("HealthStatus".to_owned(), health_schema.into());
    }

    let health_op = OperationBuilder::new()
        .operation_id(Some("get_health"))
        .summary(Some("Check API service health"))
        .description(Some(
            "Returns `200 OK` when the HTTP server is ready to accept traffic.",
        ))
        .tag(tag)
        .responses(
            ResponsesBuilder::new()
                .response(
                    "200",
                    ResponseBuilder::new()
                        .description("Service is healthy")
                        .content(
                            "application/json",
                            Content::new(Some(Ref::from_schema_name("HealthStatus"))),
                        )
                        .build(),
                )
                .build(),
        )
        .build();

    doc.paths
        .paths
        .insert(path.to_owned(), PathItem::new(UtoipaMethod::Get, health_op));
}

fn build_info_object(info: &OpenApiInfo) -> utoipa::openapi::Info {
    let mut info_builder = InfoBuilder::new().title(&info.title).version(&info.version);
    if let Some(desc) = &info.description {
        info_builder = info_builder.description(Some(desc));
    }
    if let Some(tos) = &info.terms_of_service {
        info_builder = info_builder.terms_of_service(Some(tos));
    }
    if let Some(contact) = &info.contact {
        info_builder = info_builder.contact(Some(contact.clone()));
    }
    if let Some(license) = &info.license {
        info_builder = info_builder.license(Some(license.clone()));
    }
    info_builder.build()
}

fn build_base_components(
    info: &OpenApiInfo,
    resources: &[&'static ResourceMetadata],
    dto_schemas: &[OperationDtoSchemas],
) -> ComponentsBuilder {
    let api_prefix = &info.api_prefix;
    let mut components = ComponentsBuilder::new()
        .schema("HydraError", build_hydra_error_schema(api_prefix))
        .schema(
            "HydraConstraintViolation",
            build_constraint_violation_schema(api_prefix),
        )
        .schema("HydraPartialCollectionView", build_hydra_view_schema())
        .schema("HydraIriTemplateMapping", build_hydra_mapping_schema())
        .schema("HydraIriTemplate", build_hydra_search_schema());

    if info.include_entrypoint {
        components = components.schema(
            "HydraEntrypoint",
            build_entrypoint_schema(resources, api_prefix, &info.entrypoint_path),
        );
    }

    let mut registered_dtos: HashSet<&str> = HashSet::new();
    for entry in dto_schemas {
        for schema in [entry.input, entry.output].into_iter().flatten() {
            if registered_dtos.insert(schema.name) {
                components = components.schema(schema.name, build_dto_schema(schema));
            }
        }
    }

    for (name, scheme) in &info.security_schemes {
        components = components.security_scheme(name, scheme.clone());
    }
    components
}

fn is_custom_collection_op(op: &OperationMetadata) -> bool {
    op.kind == OperationKind::Custom
        && op.processor_type.is_none()
        && op.provider_type.is_some()
        && op.method == HttpMethod::Get
        && !op.uri_template.contains("{id}")
}

fn ensure_group_schema(
    components: ComponentsBuilder,
    registered: &mut HashSet<String>,
    name: String,
    build: impl FnOnce() -> Schema,
) -> (ComponentsBuilder, String) {
    let components = if registered.insert(name.clone()) {
        components.schema(&name, build())
    } else {
        components
    };
    (components, name)
}

struct OpenApiBuildCtx<'a> {
    known_resources: &'a HashSet<&'static str>,
    dto_map: &'a BTreeMap<&'static str, OperationDtoSchemas>,
    scheme_names: &'a [&'a str],
    api_prefix: &'a str,
}

struct DefaultResourceSchemas {
    read: String,
    write: String,
    patch: String,
    collection: String,
}

fn register_resource_schemas_and_paths(
    mut components: ComponentsBuilder,
    mut paths: PathsBuilder,
    resource: &ResourceMetadata,
    ctx: &OpenApiBuildCtx<'_>,
    registered_group_schemas: &mut HashSet<String>,
) -> (ComponentsBuilder, PathsBuilder) {
    let short = resource.short_name;
    let defaults = DefaultResourceSchemas {
        read: format!("{short}.jsonld"),
        write: format!("{short}Write"),
        patch: format!("{short}Patch"),
        collection: format!("HydraCollection.{short}"),
    };

    let needs_default_write = resource.operations.iter().any(|op| {
        matches!(op.kind, OperationKind::Post | OperationKind::Put)
            && op.denormalization_groups.is_empty()
            && ctx.dto_map.get(op.name).is_none_or(|e| e.input.is_none())
    });
    let needs_default_patch = resource.operations.iter().any(|op| {
        op.kind == OperationKind::Patch
            && op.denormalization_groups.is_empty()
            && ctx.dto_map.get(op.name).is_none_or(|e| e.input.is_none())
    });
    let needs_default_collection = resource.operations.iter().any(|op| {
        (op.kind == OperationKind::GetCollection && op.normalization_groups.is_empty())
            || is_custom_collection_op(op)
    });

    components = components.schema(
        &defaults.read,
        build_read_schema(resource, ctx.known_resources, ctx.api_prefix, &[]),
    );
    if needs_default_write {
        components = components.schema(&defaults.write, build_write_schema(resource, false, &[]));
    }
    if needs_default_patch {
        components = components.schema(&defaults.patch, build_write_schema(resource, true, &[]));
    }
    if needs_default_collection {
        components = components.schema(
            &defaults.collection,
            build_collection_schema(resource, &defaults.read, ctx.api_prefix),
        );
    }

    for op in resource.operations {
        let resolved;
        (components, resolved) = resolve_operation_schemas(
            components,
            resource,
            op,
            &defaults,
            ctx,
            registered_group_schemas,
        );
        let schemas = OperationSchemas {
            read: &resolved.read,
            write: &resolved.write,
            patch: &resolved.patch,
            collection: &resolved.collection,
            dto: ctx.dto_map.get(op.name).copied(),
        };
        let operation = build_operation(resource, op, &schemas, ctx.scheme_names);
        paths = paths.path(
            op.uri_template,
            PathItem::new(map_method(op.method), operation),
        );
    }

    (components, paths)
}

fn resolve_operation_schemas(
    mut components: ComponentsBuilder,
    resource: &ResourceMetadata,
    op: &OperationMetadata,
    defaults: &DefaultResourceSchemas,
    ctx: &OpenApiBuildCtx<'_>,
    registered_group_schemas: &mut HashSet<String>,
) -> (ComponentsBuilder, DefaultResourceSchemas) {
    let short = resource.short_name;
    let read;
    (components, read) = if op.normalization_groups.is_empty() {
        (components, defaults.read.clone())
    } else {
        ensure_group_schema(
            components,
            registered_group_schemas,
            format!("{short}.{}.jsonld", op.normalization_groups.join("_")),
            || {
                build_read_schema(
                    resource,
                    ctx.known_resources,
                    ctx.api_prefix,
                    op.normalization_groups,
                )
            },
        )
    };
    let collection;
    (components, collection) = if op.normalization_groups.is_empty() {
        (components, defaults.collection.clone())
    } else {
        ensure_group_schema(
            components,
            registered_group_schemas,
            format!(
                "HydraCollection.{short}.{}",
                op.normalization_groups.join("_")
            ),
            || build_collection_schema(resource, &read, ctx.api_prefix),
        )
    };
    let write;
    (components, write) = if op.denormalization_groups.is_empty() {
        (components, defaults.write.clone())
    } else {
        ensure_group_schema(
            components,
            registered_group_schemas,
            format!("{short}.{}Write", op.denormalization_groups.join("_")),
            || build_write_schema(resource, false, op.denormalization_groups),
        )
    };
    let patch;
    (components, patch) = if op.denormalization_groups.is_empty() {
        (components, defaults.patch.clone())
    } else {
        ensure_group_schema(
            components,
            registered_group_schemas,
            format!("{short}.{}Patch", op.denormalization_groups.join("_")),
            || build_write_schema(resource, true, op.denormalization_groups),
        )
    };
    (
        components,
        DefaultResourceSchemas {
            read,
            write,
            patch,
            collection,
        },
    )
}

fn build_entrypoint_operation(tag: &str) -> utoipa::openapi::path::Operation {
    let ok_response = ResponseBuilder::new()
        .description("Hydra API Entrypoint")
        .header("Link", hydra_link_header_spec())
        .content(
            JSONLD_MEDIA_TYPE,
            Content::new(Some(Ref::from_schema_name("HydraEntrypoint"))),
        )
        .build();

    OperationBuilder::new()
        .operation_id(Some("get_entrypoint"))
        .summary(Some("Retrieve the Hydra API Entrypoint"))
        .tag(tag)
        .responses(
            ResponsesBuilder::new()
                .response("200", ok_response)
                .response("406", jsonld_response("Not acceptable", "HydraError"))
                .build(),
        )
        .build()
}

fn build_entrypoint_schema(
    resources: &[&'static ResourceMetadata],
    api_prefix: &str,
    entrypoint_path: &str,
) -> Schema {
    let mut obj = ObjectBuilder::new()
        .description(Some(
            "Hydra API Entrypoint linking to top-level resource collections.",
        ))
        .property(
            "@context",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([join_prefix(api_prefix, "/contexts/Entrypoint")]),
        )
        .property(
            "@id",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([entrypoint_path]),
        )
        .property(
            "@type",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples(["Entrypoint"]),
        )
        .required("@context")
        .required("@id")
        .required("@type");

    for resource in resources {
        let key = entrypoint_property_name(resource.short_name);
        obj = obj.property(
            key,
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
                .examples([resource.base_path]),
        );
    }

    Schema::Object(obj.build())
}

fn build_read_schema(
    resource: &ResourceMetadata,
    known_resources: &HashSet<&str>,
    api_prefix: &str,
    groups: &[&str],
) -> Schema {
    let context_example = join_prefix(api_prefix, &format!("/contexts/{}", resource.short_name));
    let id_example = format!(
        "{}/019501a0-0000-7000-8000-000000000001",
        resource.base_path
    );
    let type_example = resource
        .jsonld_types
        .first()
        .copied()
        .unwrap_or(resource.short_name);

    let mut obj = ObjectBuilder::new()
        .property(
            "@context",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([context_example]),
        )
        .property(
            "@id",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
                .examples([id_example]),
        )
        .property(
            "@type",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([type_example]),
        )
        .required("@id")
        .required("@type");

    if let Some(desc) = resource.description {
        obj = obj.description(Some(desc));
    }

    for prop in resource.properties.iter().filter(|p| {
        if groups.is_empty() {
            p.readable
        } else {
            p.read_groups.iter().any(|g| groups.contains(g))
        }
    }) {
        obj = obj.property(
            prop.serialized_name,
            property_to_ref_or_schema(prop, known_resources),
        );
        if !prop.nullable {
            obj = obj.required(prop.serialized_name);
        }
    }

    Schema::Object(obj.build())
}

fn build_write_schema(resource: &ResourceMetadata, is_patch: bool, groups: &[&str]) -> Schema {
    let mut obj = ObjectBuilder::new();
    for prop in resource.properties.iter().filter(|p| {
        if groups.is_empty() {
            p.writable
        } else {
            p.write_groups.iter().any(|g| groups.contains(g))
        }
    }) {
        obj = obj.property(prop.serialized_name, property_to_schema(prop));
        if !is_patch && prop.required {
            obj = obj.required(prop.serialized_name);
        }
    }
    Schema::Object(obj.build())
}

fn build_dto_schema(dto: &DtoSchemaMetadata) -> Schema {
    let mut obj = ObjectBuilder::new();
    if let Some(desc) = dto.description {
        obj = obj.description(Some(desc));
    }
    for field in dto.fields {
        obj = obj.property(field.serialized_name, dto_field_to_schema(field));
        if field.required {
            obj = obj.required(field.serialized_name);
        }
    }
    Schema::Object(obj.build())
}

fn dto_field_to_schema(field: &SchemaFieldMetadata) -> Schema {
    let desc = field.description.map(str::to_owned).or_else(|| {
        field
            .target_schema
            .map(|target| format!("IRI reference to `{target}` resource."))
    });
    build_typed_schema(
        field.property_type,
        field.nullable,
        desc.as_deref(),
        field.example,
    )
}

fn build_collection_schema(
    resource: &ResourceMetadata,
    member_schema_name: &str,
    api_prefix: &str,
) -> Schema {
    let members = ArrayBuilder::new()
        .items(Ref::from_schema_name(member_schema_name))
        .build();

    let obj = ObjectBuilder::new()
        .description(Some(format!(
            "Hydra collection of {} resources.",
            resource.short_name
        )))
        .property(
            "@context",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([join_prefix(
                    api_prefix,
                    &format!("/contexts/{}", resource.short_name),
                )]),
        )
        .property(
            "@id",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
                .examples([resource.base_path]),
        )
        .property(
            "@type",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples(["hydra:Collection"]),
        )
        .property(
            "hydra:totalItems",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::Integer))
                .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int64))),
        )
        .property("hydra:member", members)
        .property(
            "hydra:view",
            Ref::from_schema_name("HydraPartialCollectionView"),
        )
        .property("hydra:search", Ref::from_schema_name("HydraIriTemplate"))
        .required("@id")
        .required("@type")
        .required("hydra:member")
        .build();

    Schema::Object(obj)
}

fn build_hydra_view_schema() -> Schema {
    let iri_prop = || {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
    };

    Schema::Object(
        ObjectBuilder::new()
            .description(Some(
                "Hydra partial collection view describing pagination navigation links.",
            ))
            .property("@id", iri_prop())
            .property(
                "@type",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["hydra:PartialCollectionView"]),
            )
            .property("hydra:first", iri_prop())
            .property("hydra:last", iri_prop())
            .property("hydra:previous", iri_prop())
            .property("hydra:next", iri_prop())
            .required("@id")
            .required("@type")
            .build(),
    )
}

fn build_hydra_mapping_schema() -> Schema {
    Schema::Object(
        ObjectBuilder::new()
            .property(
                "@type",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["IriTemplateMapping"]),
            )
            .property(
                "variable",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property(
                "property",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property(
                "required",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::Boolean)),
            )
            .required("@type")
            .required("variable")
            .required("property")
            .required("required")
            .build(),
    )
}

fn build_hydra_search_schema() -> Schema {
    let mappings = ArrayBuilder::new()
        .items(Ref::from_schema_name("HydraIriTemplateMapping"))
        .build();

    Schema::Object(
        ObjectBuilder::new()
            .description(Some(
                "Hydra IRI template advertising query filters and sorting parameters.",
            ))
            .property(
                "@type",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["hydra:IriTemplate"]),
            )
            .property(
                "hydra:template",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property(
                "hydra:variableRepresentation",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["BasicRepresentation"]),
            )
            .property("hydra:mapping", mappings)
            .required("@type")
            .required("hydra:template")
            .required("hydra:mapping")
            .build(),
    )
}

fn build_hydra_error_schema(api_prefix: &str) -> Schema {
    let obj = ObjectBuilder::new()
        .description(Some(
            "JSON-LD Hydra error response carrying RFC 9457 Problem Details fields.",
        ))
        .property(
            "@context",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples([join_prefix(api_prefix, "/contexts/Error")]),
        )
        .property(
            "@id",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@type",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .examples(["hydra:Error"]),
        )
        .property(
            "title",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "detail",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "status",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::Integer))
                .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int32))),
        )
        .property(
            "type",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .required("@type")
        .required("title")
        .required("detail")
        .required("status")
        .required("type")
        .build();

    Schema::Object(obj)
}

fn build_constraint_violation_schema(api_prefix: &str) -> Schema {
    let violation_item = ObjectBuilder::new()
        .property(
            "propertyPath",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "message",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .required("propertyPath")
        .required("message")
        .build();

    let violations = ArrayBuilder::new().items(violation_item).build();

    Schema::Object(
        ObjectBuilder::new()
            .description(Some(
                "JSON-LD Hydra validation error listing property-level constraint violations.",
            ))
            .property(
                "@context",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples([join_prefix(api_prefix, "/contexts/ConstraintViolation")]),
            )
            .property(
                "@id",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property(
                "@type",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["ConstraintViolation"]),
            )
            .property(
                "title",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["Validation Failed"]),
            )
            .property(
                "detail",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property(
                "status",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::Integer))
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int32)))
                    .examples([json!(422)]),
            )
            .property(
                "type",
                ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
            )
            .property("violations", violations)
            .required("@type")
            .required("title")
            .required("detail")
            .required("status")
            .required("type")
            .required("violations")
            .build(),
    )
}

fn property_type_to_schema(kind: PropertyType, nullable: bool) -> Schema {
    build_typed_schema(kind, nullable, None, None)
}

fn build_typed_schema(
    kind: PropertyType,
    nullable: bool,
    description: Option<&str>,
    example: Option<&str>,
) -> Schema {
    let schema_type = |base: Type| {
        if nullable {
            SchemaType::from_iter([base, Type::Null])
        } else {
            SchemaType::Type(base)
        }
    };

    if kind == PropertyType::Array {
        let mut arr = ArrayBuilder::new()
            .schema_type(schema_type(Type::Array))
            .items(ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)));
        if let Some(desc) = description {
            arr = arr.description(Some(desc));
        }
        if let Some(ex) = example.map(|raw| parse_typed_example(kind, raw)) {
            arr = arr.examples([ex]);
        }
        return Schema::Array(arr.build());
    }

    let mut obj = match kind {
        PropertyType::String | PropertyType::Decimal => {
            ObjectBuilder::new().schema_type(schema_type(Type::String))
        }
        PropertyType::Iri => ObjectBuilder::new()
            .schema_type(schema_type(Type::String))
            .format(Some(SchemaFormat::Custom("iri-reference".to_owned()))),
        PropertyType::DateTime => ObjectBuilder::new()
            .schema_type(schema_type(Type::String))
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::DateTime))),
        PropertyType::Uuid => ObjectBuilder::new()
            .schema_type(schema_type(Type::String))
            .format(Some(SchemaFormat::Custom("uuid".to_owned()))),
        PropertyType::Integer => ObjectBuilder::new().schema_type(schema_type(Type::Integer)),
        PropertyType::Number => ObjectBuilder::new().schema_type(schema_type(Type::Number)),
        PropertyType::Boolean => ObjectBuilder::new().schema_type(schema_type(Type::Boolean)),
        PropertyType::Object => ObjectBuilder::new().schema_type(schema_type(Type::Object)),
        PropertyType::Array => unreachable!(),
    };

    if let Some(desc) = description {
        obj = obj.description(Some(desc));
    }
    if let Some(ex) = example.map(|raw| parse_typed_example(kind, raw)) {
        obj = obj.examples([ex]);
    }
    Schema::Object(obj.build())
}

fn parse_typed_example(kind: PropertyType, raw: &str) -> Value {
    match kind {
        PropertyType::Integer => raw
            .parse::<i64>()
            .map_or_else(|_| Value::String(raw.to_owned()), |v| json!(v)),
        PropertyType::Number => raw
            .parse::<f64>()
            .map_or_else(|_| Value::String(raw.to_owned()), |v| json!(v)),
        PropertyType::Boolean => raw
            .parse::<bool>()
            .map_or_else(|_| Value::String(raw.to_owned()), Value::Bool),
        PropertyType::Array | PropertyType::Object => {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
        }
        _ => Value::String(raw.to_owned()),
    }
}

fn property_to_schema(prop: &PropertyMetadata) -> Schema {
    if let RelationKind::Iri { target } = prop.relation {
        let desc = prop.description.map_or_else(
            || format!("IRI reference to `{target}` resource."),
            str::to_owned,
        );
        return build_typed_schema(PropertyType::Iri, prop.nullable, Some(&desc), prop.example);
    }

    build_typed_schema(
        prop.property_type,
        prop.nullable,
        prop.description,
        prop.example,
    )
}

fn property_to_ref_or_schema(
    prop: &PropertyMetadata,
    known_resources: &HashSet<&str>,
) -> RefOr<Schema> {
    if let RelationKind::Embedded { target, .. } = prop.relation
        && !prop.nullable
        && known_resources.contains(target)
    {
        return RefOr::Ref(Ref::from_schema_name(format!("{target}.jsonld")));
    }

    RefOr::T(property_to_schema(prop))
}

fn operation_requires_auth(op: &OperationMetadata) -> bool {
    op.security.is_some_and(SecurityExpr::requires_auth)
        || op
            .security_post_denormalize
            .is_some_and(SecurityExpr::requires_auth)
        || op.has_security_fn
}

struct OperationSchemas<'a> {
    read: &'a str,
    write: &'a str,
    patch: &'a str,
    collection: &'a str,
    dto: Option<OperationDtoSchemas>,
}

fn build_operation(
    resource: &ResourceMetadata,
    op: &OperationMetadata,
    schemas: &OperationSchemas<'_>,
    scheme_names: &[&str],
) -> utoipa::openapi::path::Operation {
    let summary = op.summary.map_or_else(
        || default_summary(resource.short_name, op.kind),
        str::to_owned,
    );
    let tag = op.tag.or(resource.tag).unwrap_or(resource.short_name);

    let mut builder = OperationBuilder::new()
        .operation_id(Some(op.name))
        .summary(Some(summary))
        .tag(tag);

    if op.deprecated {
        builder = builder.deprecated(Some(Deprecated::True));
    }

    if let Some(description) = build_operation_description(op) {
        builder = builder.description(Some(description));
    }

    if operation_requires_auth(op) {
        for scheme in scheme_names {
            builder = builder.security(SecurityRequirement::new(*scheme, Vec::<String>::new()));
        }
    }

    if !op.uri_variables.is_empty() {
        for var in op.uri_variables {
            builder = builder.parameter(uri_var_path_parameter(var));
        }
    } else if op.uri_template.contains("{id}") {
        builder = builder.parameter(id_path_parameter(resource));
    }

    if op.kind == OperationKind::GetCollection {
        builder = add_collection_parameters(builder, resource);
    }

    if matches!(op.kind, OperationKind::Get | OperationKind::GetCollection)
        && resource.property_filter_enabled
    {
        builder = builder.parameter(property_filter_parameter());
    }

    builder = apply_request_body(builder, op, schemas.write, schemas.patch, schemas.dto);

    let responses = build_responses(op, schemas.read, schemas.collection, schemas.dto);
    builder.responses(responses).build()
}

fn apply_request_body(
    builder: OperationBuilder,
    op: &OperationMetadata,
    write_schema: &str,
    patch_schema: &str,
    dto_entry: Option<OperationDtoSchemas>,
) -> OperationBuilder {
    let input_dto = dto_entry.and_then(|e| e.input);
    match op.kind {
        OperationKind::Post | OperationKind::Put => {
            let schema_name = input_dto.map_or(write_schema, |d| d.name);
            builder.request_body(Some(
                RequestBodyBuilder::new()
                    .required(Some(Required::True))
                    .content(
                        JSONLD_MEDIA_TYPE,
                        Content::new(Some(Ref::from_schema_name(schema_name))),
                    )
                    .build(),
            ))
        }
        OperationKind::Patch => {
            let schema_name = input_dto.map_or(patch_schema, |d| d.name);
            builder.request_body(Some(
                RequestBodyBuilder::new()
                    .required(Some(Required::True))
                    .content(
                        MERGE_PATCH_MEDIA_TYPE,
                        Content::new(Some(Ref::from_schema_name(schema_name))),
                    )
                    .build(),
            ))
        }
        OperationKind::Custom => {
            if !matches!(
                op.method,
                HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
            ) {
                return builder;
            }
            let media_type = if op.method == HttpMethod::Patch {
                MERGE_PATCH_MEDIA_TYPE
            } else {
                JSONLD_MEDIA_TYPE
            };
            if let Some(dto) = input_dto {
                builder.request_body(Some(
                    RequestBodyBuilder::new()
                        .required(Some(Required::True))
                        .content(
                            media_type,
                            Content::new(Some(Ref::from_schema_name(dto.name))),
                        )
                        .build(),
                ))
            } else if dto_entry.is_some_and(|e| e.has_custom_input) || op.processor_type.is_some() {
                builder.request_body(Some(
                    RequestBodyBuilder::new()
                        .required(Some(Required::False))
                        .content(
                            media_type,
                            Content::new(Some(
                                ObjectBuilder::new()
                                    .schema_type(SchemaType::Type(Type::Object))
                                    .build(),
                            )),
                        )
                        .build(),
                ))
            } else {
                builder
            }
        }
        _ => builder,
    }
}

fn build_operation_description(op: &OperationMetadata) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(desc) = op.description {
        parts.push(desc.to_owned());
    }
    if let Some(reason) = op.deprecation_reason {
        parts.push(format!("Deprecated: {reason}"));
    }
    if let Some(sunset) = op.sunset {
        parts.push(format!("Sunset: {sunset}"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

fn add_collection_parameters(
    mut builder: OperationBuilder,
    resource: &ResourceMetadata,
) -> OperationBuilder {
    builder = builder.parameter(query_int_parameter("page", "1-based page number"));
    if resource.pagination.client_items_per_page {
        builder = builder.parameter(query_int_parameter(
            "itemsPerPage",
            "Number of items per page",
        ));
    }
    if resource.pagination.client_partial {
        builder = builder.parameter(query_typed_parameter(
            "partial",
            "Disable total count query when true",
            Type::Boolean,
        ));
    }
    if resource.pagination.cursor {
        builder = builder.parameter(query_typed_parameter(
            "cursor",
            "Opaque cursor token for keyset pagination",
            Type::String,
        ));
    }
    for filter in resource.filters {
        if filter.kind == FilterKind::Property {
            continue;
        }
        builder = builder.parameter(filter_query_parameter(filter));
    }
    builder
}

fn property_filter_parameter() -> Parameter {
    ParameterBuilder::new()
        .name("properties[]")
        .parameter_in(ParameterIn::Query)
        .required(Required::False)
        .description(Some(
            "Sparse fieldset: limit returned JSON-LD properties to the listed field names",
        ))
        .schema(Some(
            ArrayBuilder::new()
                .items(ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)))
                .build(),
        ))
        .build()
}

fn filter_query_parameter(filter: &FilterMetadata) -> Parameter {
    let ty = match filter.kind {
        FilterKind::Boolean | FilterKind::Exists => Type::Boolean,
        _ => Type::String,
    };
    query_typed_parameter(
        filter.variable,
        &format!("Filter on `{}`", filter.property),
        ty,
    )
}

fn hydra_link_header_spec() -> utoipa::openapi::header::Header {
    HeaderBuilder::new()
        .description(Some(format!(
            "RFC 8288 Hydra ApiDocumentation link (rel=\"{HYDRA_API_DOCS_LINK_REL}\")"
        )))
        .schema(Some(
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::String))
                .build(),
        ))
        .build()
}

fn jsonld_response(description: &str, schema_name: &str) -> utoipa::openapi::Response {
    ResponseBuilder::new()
        .description(description)
        .content(
            JSONLD_MEDIA_TYPE,
            Content::new(Some(Ref::from_schema_name(schema_name))),
        )
        .build()
}

fn success_response_with_headers(
    mut builder: ResponseBuilder,
    op: &OperationMetadata,
) -> utoipa::openapi::Response {
    builder = builder.header("Link", hydra_link_header_spec());
    if op.deprecated {
        builder = builder.header(
            "Deprecation",
            HeaderBuilder::new()
                .description(Some(
                    "Indicates that this operation is deprecated (`true`).",
                ))
                .schema(Some(
                    ObjectBuilder::new()
                        .schema_type(SchemaType::Type(Type::String))
                        .build(),
                ))
                .build(),
        );
    }
    if let Some(sunset) = op.sunset {
        builder = builder.header(
            "Sunset",
            HeaderBuilder::new()
                .description(Some(format!(
                    "RFC 8594 planned removal date for this operation ({sunset})."
                )))
                .schema(Some(
                    ObjectBuilder::new()
                        .schema_type(SchemaType::Type(Type::String))
                        .build(),
                ))
                .build(),
        );
    }
    builder.build()
}

fn success_jsonld_response(
    description: &str,
    schema_name: &str,
    op: &OperationMetadata,
) -> utoipa::openapi::Response {
    success_response_with_headers(
        ResponseBuilder::new().description(description).content(
            JSONLD_MEDIA_TYPE,
            Content::new(Some(Ref::from_schema_name(schema_name))),
        ),
        op,
    )
}

fn with_write_error_responses(builder: ResponsesBuilder) -> ResponsesBuilder {
    builder
        .response(
            "400",
            jsonld_response("Invalid input payload", "HydraError"),
        )
        .response(
            "415",
            jsonld_response("Unsupported media type", "HydraError"),
        )
        .response(
            "422",
            jsonld_response("Validation failed", "HydraConstraintViolation"),
        )
}

fn build_responses(
    op: &OperationMetadata,
    read_schema: &str,
    collection_schema: &str,
    dto_entry: Option<OperationDtoSchemas>,
) -> utoipa::openapi::Responses {
    let status_key = op.status_code.as_u16().to_string();
    let output_dto = dto_entry.and_then(|e| e.output);
    let has_custom_output = dto_entry.is_some_and(|e| e.has_custom_output);
    let success_schema = output_dto.map_or(read_schema, |d| d.name);

    let responses = match op.kind {
        OperationKind::Get => ResponsesBuilder::new()
            .response(
                status_key,
                success_jsonld_response("Resource retrieved", read_schema, op),
            )
            .response("404", jsonld_response("Resource not found", "HydraError")),
        OperationKind::GetCollection => ResponsesBuilder::new()
            .response(
                status_key,
                success_jsonld_response("Hydra collection retrieved", collection_schema, op),
            )
            .response(
                "400",
                jsonld_response("Invalid pagination or query parameters", "HydraError"),
            ),
        OperationKind::Post => with_write_error_responses(ResponsesBuilder::new().response(
            status_key,
            success_jsonld_response("Resource created", success_schema, op),
        )),
        OperationKind::Patch | OperationKind::Put => {
            with_write_error_responses(ResponsesBuilder::new().response(
                status_key,
                success_jsonld_response("Resource updated", success_schema, op),
            ))
            .response("404", jsonld_response("Resource not found", "HydraError"))
        }
        OperationKind::Delete => ResponsesBuilder::new()
            .response(
                status_key,
                success_response_with_headers(
                    ResponseBuilder::new().description("Resource deleted"),
                    op,
                ),
            )
            .response("404", jsonld_response("Resource not found", "HydraError")),
        OperationKind::Custom => build_custom_responses(
            op,
            &status_key,
            read_schema,
            collection_schema,
            output_dto,
            has_custom_output,
        ),
    };

    let responses = if operation_requires_auth(op) {
        responses
            .response(
                "401",
                jsonld_response("Authentication required", "HydraError"),
            )
            .response("403", jsonld_response("Access denied", "HydraError"))
    } else {
        responses
    };

    responses
        .response("406", jsonld_response("Not acceptable", "HydraError"))
        .build()
}

fn build_custom_responses(
    op: &OperationMetadata,
    status_key: &str,
    read_schema: &str,
    collection_schema: &str,
    output_dto: Option<&DtoSchemaMetadata>,
    has_custom_output: bool,
) -> ResponsesBuilder {
    let success = if op.status_code == StatusCode::NO_CONTENT {
        success_response_with_headers(
            ResponseBuilder::new().description("Operation succeeded"),
            op,
        )
    } else if let Some(dto) = output_dto {
        success_jsonld_response("Operation succeeded", dto.name, op)
    } else if has_custom_output {
        success_response_with_headers(
            ResponseBuilder::new()
                .description("Custom operation succeeded")
                .content(
                    JSONLD_MEDIA_TYPE,
                    Content::new(Some(
                        ObjectBuilder::new()
                            .schema_type(SchemaType::Type(Type::Object))
                            .build(),
                    )),
                ),
            op,
        )
    } else if is_custom_collection_op(op) {
        success_jsonld_response("Hydra collection retrieved", collection_schema, op)
    } else {
        success_jsonld_response("Operation succeeded", read_schema, op)
    };

    let mut builder = ResponsesBuilder::new().response(status_key, success);
    if matches!(
        op.method,
        HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
    ) {
        builder = with_write_error_responses(builder);
    }
    if op.uri_template.contains("{id}") || op.provider_type.is_some() {
        builder = builder.response("404", jsonld_response("Resource not found", "HydraError"));
    }
    builder
}

fn uri_var_path_parameter(var: &UriVariableMetadata) -> Parameter {
    ParameterBuilder::new()
        .name(var.name)
        .parameter_in(ParameterIn::Path)
        .required(Required::True)
        .description(Some(format!("Path parameter `{}`", var.name)))
        .schema(Some(property_type_to_schema(var.property_type, false)))
        .build()
}

fn id_path_parameter(resource: &ResourceMetadata) -> Parameter {
    let schema = resource.identifier_property().map_or_else(
        || {
            Schema::Object(
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .build(),
            )
        },
        property_to_schema,
    );

    ParameterBuilder::new()
        .name("id")
        .parameter_in(ParameterIn::Path)
        .required(Required::True)
        .description(Some(format!("{} identifier", resource.short_name)))
        .schema(Some(schema))
        .build()
}

fn query_int_parameter(name: &str, description: &str) -> Parameter {
    query_typed_parameter(name, description, Type::Integer)
}

fn query_typed_parameter(name: &str, description: &str, ty: Type) -> Parameter {
    ParameterBuilder::new()
        .name(name)
        .parameter_in(ParameterIn::Query)
        .required(Required::False)
        .description(Some(description))
        .schema(Some(
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(ty))
                .build(),
        ))
        .build()
}

fn default_summary(short_name: &str, kind: OperationKind) -> String {
    match kind {
        OperationKind::Get => format!("Retrieve a {short_name} resource"),
        OperationKind::GetCollection => {
            format!("Retrieve the collection of {short_name} resources")
        }
        OperationKind::Post => format!("Create a {short_name} resource"),
        OperationKind::Put => format!("Replace a {short_name} resource"),
        OperationKind::Patch => format!("Update a {short_name} resource"),
        OperationKind::Delete => format!("Delete a {short_name} resource"),
        OperationKind::Custom => format!("Execute custom {short_name} operation"),
    }
}

const fn map_method(method: HttpMethod) -> UtoipaMethod {
    match method {
        HttpMethod::Get => UtoipaMethod::Get,
        HttpMethod::Post => UtoipaMethod::Post,
        HttpMethod::Put => UtoipaMethod::Put,
        HttpMethod::Patch => UtoipaMethod::Patch,
        HttpMethod::Delete => UtoipaMethod::Delete,
    }
}

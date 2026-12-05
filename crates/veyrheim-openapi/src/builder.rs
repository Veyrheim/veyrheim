//! Programmatic OpenAPI 3.1 document generation from static [`ResourceMetadata`].

use std::collections::HashSet;
use std::fmt;

use serde_json::json;
use utoipa::openapi::header::HeaderBuilder;
use utoipa::openapi::path::{
    HttpMethod as UtoipaMethod, OperationBuilder, Parameter, ParameterBuilder, ParameterIn,
    PathItem, PathsBuilder,
};
use utoipa::openapi::request_body::RequestBodyBuilder;
use utoipa::openapi::response::{ResponseBuilder, ResponsesBuilder};
use utoipa::openapi::schema::{
    ArrayBuilder, ComponentsBuilder, KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type,
};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{
    Content, Deprecated, InfoBuilder, OpenApi, OpenApiBuilder, OpenApiVersion, Ref, RefOr,
    Required, Schema,
};
use veyrheim_core::{
    FilterKind, FilterMetadata, HttpMethod, OperationKind, OperationMetadata, PropertyMetadata,
    PropertyType, RelationKind, ResourceMetadata, UriVariableMetadata,
};
use veyrheim_jsonld::{
    HYDRA_API_DOCS_LINK_REL, JSONLD_MEDIA_TYPE, MERGE_PATCH_MEDIA_TYPE, entrypoint_property_name,
    join_prefix, normalize_prefix,
};

/// Metadata placed in the top-level OpenAPI `info` object, together with optional security scheme
/// definitions registered in `components.securitySchemes`.
///
/// # Examples
///
/// ```
/// use veyrheim_openapi::OpenApiInfo;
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
    /// Security schemes emitted under `components.securitySchemes`.
    pub security_schemes: Vec<(String, SecurityScheme)>,
    /// Optional API route prefix (for example `"/api"`) applied to Entrypoint and `@context` examples.
    pub api_prefix: String,
    /// Hydra Entrypoint path documented in OpenAPI (defaults to `"/"`, or `api_prefix` when set).
    pub entrypoint_path: String,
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
            .field("api_prefix", &self.api_prefix)
            .field("entrypoint_path", &self.entrypoint_path)
            .field("security_schemes", &scheme_names)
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
            security_schemes: Vec::new(),
            api_prefix: String::new(),
            entrypoint_path: "/".to_owned(),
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

    /// Sets the optional OpenAPI description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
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
/// `HydraIriTemplateMapping`, `HydraEntrypoint`, `HydraError`, and `HydraConstraintViolation`),
/// Hydra Entrypoint (`GET /`), and path items with deprecation/sunset metadata, filter/pagination
/// query parameters, and response headers.
pub fn build_openapi(info: &OpenApiInfo, resources: &[&'static ResourceMetadata]) -> OpenApi {
    let mut info_builder = InfoBuilder::new().title(&info.title).version(&info.version);
    if let Some(desc) = &info.description {
        info_builder = info_builder.description(Some(desc));
    }

    let known_resources: HashSet<&str> = resources.iter().map(|r| r.short_name).collect();

    let api_prefix = &info.api_prefix;
    let entrypoint_path = &info.entrypoint_path;

    let mut components = ComponentsBuilder::new()
        .schema(
            "HydraEntrypoint",
            build_entrypoint_schema(resources, api_prefix, entrypoint_path),
        )
        .schema("HydraError", build_hydra_error_schema(api_prefix))
        .schema(
            "HydraConstraintViolation",
            build_constraint_violation_schema(api_prefix),
        )
        .schema("HydraPartialCollectionView", build_hydra_view_schema())
        .schema("HydraIriTemplateMapping", build_hydra_mapping_schema())
        .schema("HydraIriTemplate", build_hydra_search_schema());

    for (name, scheme) in &info.security_schemes {
        components = components.security_scheme(name, scheme.clone());
    }

    let mut paths = PathsBuilder::new().path(
        entrypoint_path,
        PathItem::new(UtoipaMethod::Get, build_entrypoint_operation()),
    );

    for resource in resources {
        let short = resource.short_name;
        let read_schema_name = format!("{short}.jsonld");
        let write_schema_name = format!("{short}Write");
        let patch_schema_name = format!("{short}Patch");
        let collection_schema_name = format!("HydraCollection.{short}");

        components = components
            .schema(
                &read_schema_name,
                build_read_schema(resource, &known_resources, api_prefix),
            )
            .schema(&write_schema_name, build_write_schema(resource, false))
            .schema(&patch_schema_name, build_write_schema(resource, true))
            .schema(
                &collection_schema_name,
                build_collection_schema(resource, &read_schema_name, api_prefix),
            );

        for op in resource.operations {
            let method = map_method(op.method);
            let operation = build_operation(
                resource,
                op,
                &read_schema_name,
                &write_schema_name,
                &patch_schema_name,
                &collection_schema_name,
            );
            paths = paths.path(op.uri_template, PathItem::new(method, operation));
        }
    }

    OpenApiBuilder::new()
        .openapi(OpenApiVersion::Version31)
        .info(info_builder.build())
        .paths(paths.build())
        .components(Some(components.build()))
        .build()
}

fn build_entrypoint_operation() -> utoipa::openapi::path::Operation {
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
        .tag("Entrypoint")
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

    for prop in resource.properties.iter().filter(|p| p.readable) {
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

fn build_write_schema(resource: &ResourceMetadata, is_patch: bool) -> Schema {
    let mut obj = ObjectBuilder::new();
    for prop in resource.properties.iter().filter(|p| p.writable) {
        obj = obj.property(prop.serialized_name, property_to_schema(prop));
        if !is_patch && prop.required {
            obj = obj.required(prop.serialized_name);
        }
    }
    Schema::Object(obj.build())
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
    let schema_type = |base: Type| {
        if nullable {
            SchemaType::from_iter([base, Type::Null])
        } else {
            SchemaType::Type(base)
        }
    };

    match kind {
        PropertyType::String | PropertyType::Decimal => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::String))
                .build(),
        ),
        PropertyType::Iri => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::String))
                .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
                .build(),
        ),
        PropertyType::DateTime => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::String))
                .format(Some(SchemaFormat::KnownFormat(KnownFormat::DateTime)))
                .build(),
        ),
        PropertyType::Uuid => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::String))
                .format(Some(SchemaFormat::Custom("uuid".to_owned())))
                .build(),
        ),
        PropertyType::Integer => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::Integer))
                .build(),
        ),
        PropertyType::Number => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::Number))
                .build(),
        ),
        PropertyType::Boolean => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::Boolean))
                .build(),
        ),
        PropertyType::Array => Schema::Array(
            ArrayBuilder::new()
                .schema_type(schema_type(Type::Array))
                .items(ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)))
                .build(),
        ),
        PropertyType::Object => Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type(Type::Object))
                .build(),
        ),
    }
}

fn property_to_schema(prop: &PropertyMetadata) -> Schema {
    if let RelationKind::Iri { target } = prop.relation {
        let schema_type = if prop.nullable {
            SchemaType::from_iter([Type::String, Type::Null])
        } else {
            SchemaType::Type(Type::String)
        };
        return Schema::Object(
            ObjectBuilder::new()
                .schema_type(schema_type)
                .format(Some(SchemaFormat::Custom("iri-reference".to_owned())))
                .description(Some(format!("IRI reference to `{target}` resource.")))
                .build(),
        );
    }

    property_type_to_schema(prop.property_type, prop.nullable)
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

fn build_operation(
    resource: &ResourceMetadata,
    op: &OperationMetadata,
    read_schema: &str,
    write_schema: &str,
    patch_schema: &str,
    collection_schema: &str,
) -> utoipa::openapi::path::Operation {
    let summary = op.summary.map_or_else(
        || default_summary(resource.short_name, op.kind),
        str::to_owned,
    );

    let mut builder = OperationBuilder::new()
        .operation_id(Some(op.name))
        .summary(Some(summary))
        .tag(resource.short_name);

    if op.deprecated {
        builder = builder.deprecated(Some(Deprecated::True));
    }

    if let Some(description) = build_operation_description(op) {
        builder = builder.description(Some(description));
    }

    if op.is_subresource {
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

    builder = match op.kind {
        OperationKind::Post | OperationKind::Put => builder.request_body(Some(
            RequestBodyBuilder::new()
                .required(Some(Required::True))
                .content(
                    JSONLD_MEDIA_TYPE,
                    Content::new(Some(Ref::from_schema_name(write_schema))),
                )
                .build(),
        )),
        OperationKind::Patch => builder.request_body(Some(
            RequestBodyBuilder::new()
                .required(Some(Required::True))
                .content(
                    MERGE_PATCH_MEDIA_TYPE,
                    Content::new(Some(Ref::from_schema_name(patch_schema))),
                )
                .build(),
        )),
        OperationKind::Custom => {
            if matches!(
                op.method,
                HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
            ) {
                builder.request_body(Some(
                    RequestBodyBuilder::new()
                        .required(Some(Required::False))
                        .content(
                            JSONLD_MEDIA_TYPE,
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
    };

    let responses = build_responses(op, read_schema, collection_schema);
    builder.responses(responses).build()
}

fn build_operation_description(op: &OperationMetadata) -> Option<String> {
    let mut parts = Vec::new();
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

fn build_responses(
    op: &OperationMetadata,
    read_schema: &str,
    collection_schema: &str,
) -> utoipa::openapi::Responses {
    let status_key = op.status_code.as_u16().to_string();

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
        OperationKind::Post => ResponsesBuilder::new()
            .response(
                status_key,
                success_jsonld_response("Resource created", read_schema, op),
            )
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
            ),
        OperationKind::Patch | OperationKind::Put => ResponsesBuilder::new()
            .response(
                status_key,
                success_jsonld_response("Resource updated", read_schema, op),
            )
            .response(
                "400",
                jsonld_response("Invalid input payload", "HydraError"),
            )
            .response("404", jsonld_response("Resource not found", "HydraError"))
            .response(
                "415",
                jsonld_response("Unsupported media type", "HydraError"),
            )
            .response(
                "422",
                jsonld_response("Validation failed", "HydraConstraintViolation"),
            ),
        OperationKind::Delete => ResponsesBuilder::new()
            .response(
                status_key,
                success_response_with_headers(
                    ResponseBuilder::new().description("Resource deleted"),
                    op,
                ),
            )
            .response("404", jsonld_response("Resource not found", "HydraError")),
        OperationKind::Custom => ResponsesBuilder::new().response(
            status_key,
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
            ),
        ),
    };

    let responses = if op.security.is_some() || op.security_post_denormalize.is_some() {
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

//! Programmatic OpenAPI 3.1 document generation from static [`ResourceMetadata`].

use utoipa::openapi::path::{
    HttpMethod as UtoipaMethod, OperationBuilder, Parameter, ParameterBuilder, ParameterIn,
    PathItem, PathsBuilder,
};
use utoipa::openapi::request_body::RequestBodyBuilder;
use utoipa::openapi::response::{ResponseBuilder, ResponsesBuilder};
use utoipa::openapi::schema::{
    ArrayBuilder, ComponentsBuilder, KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type,
};
use utoipa::openapi::{
    Content, InfoBuilder, OpenApi, OpenApiBuilder, OpenApiVersion, Ref, Required, Schema,
};
use veyrheim_core::{
    FilterKind, FilterMetadata, HttpMethod, OperationKind, OperationMetadata, PropertyMetadata,
    PropertyType, ResourceMetadata, UriVariableMetadata,
};
use veyrheim_jsonld::{JSONLD_MEDIA_TYPE, MERGE_PATCH_MEDIA_TYPE};

/// Metadata placed in the top-level OpenAPI `info` object.
///
/// # Examples
///
/// ```
/// use veyrheim_openapi::OpenApiInfo;
///
/// let info = OpenApiInfo::new("Bookstore API", "1.0.0")
///     .with_description("JSON-LD / Hydra API powered by Veyrheim");
/// assert_eq!(info.title, "Bookstore API");
/// assert_eq!(info.version, "1.0.0");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApiInfo {
    /// API title shown in documentation UIs.
    pub title: String,
    /// API version string.
    pub version: String,
    /// Optional Markdown API description.
    pub description: Option<String>,
}

impl OpenApiInfo {
    /// Creates a new [`OpenApiInfo`] with a title and version.
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            description: None,
        }
    }

    /// Sets the optional OpenAPI description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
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
/// `HydraCollection.{ShortName}`, and `HydraError`) plus path items and filter/pagination query
/// parameters for every declared operation and subresource.
pub fn build_openapi(info: &OpenApiInfo, resources: &[&'static ResourceMetadata]) -> OpenApi {
    let mut info_builder = InfoBuilder::new().title(&info.title).version(&info.version);
    if let Some(desc) = &info.description {
        info_builder = info_builder.description(Some(desc));
    }

    let mut components = ComponentsBuilder::new().schema("HydraError", build_hydra_error_schema());
    let mut paths = PathsBuilder::new();

    for resource in resources {
        let short = resource.short_name;
        let read_schema_name = format!("{short}.jsonld");
        let write_schema_name = format!("{short}Write");
        let patch_schema_name = format!("{short}Patch");
        let collection_schema_name = format!("HydraCollection.{short}");

        components = components
            .schema(&read_schema_name, build_read_schema(resource))
            .schema(&write_schema_name, build_write_schema(resource, false))
            .schema(&patch_schema_name, build_write_schema(resource, true))
            .schema(
                &collection_schema_name,
                build_collection_schema(&read_schema_name),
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

fn build_read_schema(resource: &ResourceMetadata) -> Schema {
    let mut obj = ObjectBuilder::new()
        .property(
            "@context",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@id",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@type",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .required("@id")
        .required("@type");

    if let Some(desc) = resource.description {
        obj = obj.description(Some(desc));
    }

    for prop in resource.properties.iter().filter(|p| p.readable) {
        obj = obj.property(prop.serialized_name, property_to_schema(prop));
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

fn build_collection_schema(member_schema_name: &str) -> Schema {
    let members = ArrayBuilder::new()
        .items(Ref::from_schema_name(member_schema_name))
        .build();

    let obj = ObjectBuilder::new()
        .property(
            "@context",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@id",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@type",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "hydra:totalItems",
            ObjectBuilder::new()
                .schema_type(SchemaType::Type(Type::Integer))
                .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int64))),
        )
        .property("hydra:member", members)
        .required("@id")
        .required("@type")
        .required("hydra:member")
        .build();

    Schema::Object(obj)
}

fn build_hydra_error_schema() -> Schema {
    let obj = ObjectBuilder::new()
        .property(
            "@context",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@id",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
        )
        .property(
            "@type",
            ObjectBuilder::new().schema_type(SchemaType::Type(Type::String)),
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
    property_type_to_schema(prop.property_type, prop.nullable)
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
        _ => builder,
    };

    let responses = build_responses(op, read_schema, collection_schema);
    builder.responses(responses).build()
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
        builder = builder.parameter(filter_query_parameter(filter));
    }
    builder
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

fn jsonld_response(description: &str, schema_name: &str) -> utoipa::openapi::Response {
    ResponseBuilder::new()
        .description(description)
        .content(
            JSONLD_MEDIA_TYPE,
            Content::new(Some(Ref::from_schema_name(schema_name))),
        )
        .build()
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
                jsonld_response("Resource retrieved", read_schema),
            )
            .response("404", jsonld_response("Resource not found", "HydraError")),
        OperationKind::GetCollection => ResponsesBuilder::new()
            .response(
                status_key,
                jsonld_response("Hydra collection retrieved", collection_schema),
            )
            .response(
                "400",
                jsonld_response("Invalid pagination or query parameters", "HydraError"),
            ),
        OperationKind::Post => ResponsesBuilder::new()
            .response(status_key, jsonld_response("Resource created", read_schema))
            .response(
                "400",
                jsonld_response("Invalid input payload", "HydraError"),
            )
            .response(
                "415",
                jsonld_response("Unsupported media type", "HydraError"),
            )
            .response("422", jsonld_response("Validation failed", "HydraError")),
        OperationKind::Patch | OperationKind::Put => ResponsesBuilder::new()
            .response(status_key, jsonld_response("Resource updated", read_schema))
            .response(
                "400",
                jsonld_response("Invalid input payload", "HydraError"),
            )
            .response("404", jsonld_response("Resource not found", "HydraError"))
            .response(
                "415",
                jsonld_response("Unsupported media type", "HydraError"),
            )
            .response("422", jsonld_response("Validation failed", "HydraError")),
        OperationKind::Delete => ResponsesBuilder::new()
            .response(
                status_key,
                ResponseBuilder::new()
                    .description("Resource deleted")
                    .build(),
            )
            .response("404", jsonld_response("Resource not found", "HydraError")),
        OperationKind::Custom => ResponsesBuilder::new().response(
            status_key,
            ResponseBuilder::new()
                .description("Operation succeeded")
                .build(),
        ),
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

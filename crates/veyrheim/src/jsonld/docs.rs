//! Hydra `hydra:ApiDocumentation` (`GET /docs.jsonld`) generation from static metadata.

use crate::core::{
    OperationKind, OperationMetadata, PropertyMetadata, PropertyType, RelationKind,
    ResourceMetadata,
};
use serde_json::{Map, Value};

use crate::jsonld::context::HYDRA_VOCAB;
use crate::jsonld::entrypoint::entrypoint_property_name;

/// Metadata embedded at the top level of a generated `hydra:ApiDocumentation` document.
///
/// # Examples
///
/// ```
/// use veyrheim::jsonld::HydraDocInfo;
///
/// let info = HydraDocInfo::new("Bookstore API", "/docs.jsonld")
///     .with_description("JSON-LD / Hydra catalog API");
/// assert_eq!(info.title, "Bookstore API");
/// assert_eq!(info.docs_path, "/docs.jsonld");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydraDocInfo {
    /// Human-readable API title (`hydra:title`).
    pub title: String,
    /// Optional human-readable API description (`hydra:description`).
    pub description: Option<String>,
    /// Canonical IRI path of this Hydra documentation document (default `"/docs.jsonld"`).
    pub docs_path: String,
    /// Canonical IRI path of the API entrypoint (default `"/"`).
    pub entrypoint_path: String,
}

impl HydraDocInfo {
    /// Creates a new [`HydraDocInfo`] with a title and documentation path.
    pub fn new(title: impl Into<String>, docs_path: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            docs_path: docs_path.into(),
            entrypoint_path: "/".to_owned(),
        }
    }

    /// Sets the optional description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

impl Default for HydraDocInfo {
    fn default() -> Self {
        Self::new("Veyrheim API", "/docs.jsonld")
    }
}

/// Builds a complete JSON-LD `hydra:ApiDocumentation` document describing the entrypoint, all
/// registered resources (classes, properties, operations), and Hydra error classes.
pub fn build_api_documentation(
    info: &HydraDocInfo,
    resources: &[&'static ResourceMetadata],
) -> Value {
    let mut doc = Map::new();
    doc.insert("@context".to_owned(), build_docs_context(&info.docs_path));
    doc.insert("@id".to_owned(), Value::String(info.docs_path.clone()));
    doc.insert(
        "@type".to_owned(),
        Value::String("hydra:ApiDocumentation".to_owned()),
    );
    doc.insert("hydra:title".to_owned(), Value::String(info.title.clone()));
    if let Some(desc) = &info.description {
        doc.insert("hydra:description".to_owned(), Value::String(desc.clone()));
    }
    doc.insert(
        "hydra:entrypoint".to_owned(),
        Value::String(info.entrypoint_path.clone()),
    );

    let mut classes = Vec::with_capacity(resources.len() + 3);
    classes.push(build_entrypoint_class(resources));
    for resource in resources {
        classes.push(build_resource_class(resource));
    }
    classes.push(build_error_class());
    classes.push(build_constraint_violation_class());

    doc.insert("hydra:supportedClass".to_owned(), Value::Array(classes));
    Value::Object(doc)
}

fn build_docs_context(docs_path: &str) -> Value {
    let mut ctx = Map::new();
    ctx.insert("@vocab".to_owned(), Value::String(format!("{docs_path}#")));
    ctx.insert("hydra".to_owned(), Value::String(HYDRA_VOCAB.to_owned()));
    ctx.insert(
        "rdf".to_owned(),
        Value::String("http://www.w3.org/1999/02/22-rdf-syntax-ns#".to_owned()),
    );
    ctx.insert(
        "rdfs".to_owned(),
        Value::String("http://www.w3.org/2000/01/rdf-schema#".to_owned()),
    );
    ctx.insert(
        "xmls".to_owned(),
        Value::String("http://www.w3.org/2001/XMLSchema#".to_owned()),
    );
    ctx.insert(
        "owl".to_owned(),
        Value::String("http://www.w3.org/2002/07/owl#".to_owned()),
    );

    let mut domain = Map::new();
    domain.insert("@id".to_owned(), Value::String("rdfs:domain".to_owned()));
    domain.insert("@type".to_owned(), Value::String("@id".to_owned()));
    ctx.insert("domain".to_owned(), Value::Object(domain));

    let mut range = Map::new();
    range.insert("@id".to_owned(), Value::String("rdfs:range".to_owned()));
    range.insert("@type".to_owned(), Value::String("@id".to_owned()));
    ctx.insert("range".to_owned(), Value::Object(range));

    let mut expects = Map::new();
    expects.insert("@id".to_owned(), Value::String("hydra:expects".to_owned()));
    expects.insert("@type".to_owned(), Value::String("@id".to_owned()));
    ctx.insert("expects".to_owned(), Value::Object(expects));

    let mut returns = Map::new();
    returns.insert("@id".to_owned(), Value::String("hydra:returns".to_owned()));
    returns.insert("@type".to_owned(), Value::String("@id".to_owned()));
    ctx.insert("returns".to_owned(), Value::Object(returns));

    Value::Object(ctx)
}

fn build_entrypoint_class(resources: &[&'static ResourceMetadata]) -> Value {
    let mut class = Map::new();
    class.insert("@id".to_owned(), Value::String("#Entrypoint".to_owned()));
    class.insert("@type".to_owned(), Value::String("hydra:Class".to_owned()));
    class.insert(
        "hydra:title".to_owned(),
        Value::String("The API entrypoint".to_owned()),
    );

    let props: Vec<Value> = resources
        .iter()
        .map(|resource| {
            let key = entrypoint_property_name(resource.short_name);
            let mut prop = Map::new();
            prop.insert(
                "@id".to_owned(),
                Value::String(format!("#Entrypoint/{key}")),
            );
            prop.insert("@type".to_owned(), Value::String("hydra:Link".to_owned()));
            prop.insert("rdfs:label".to_owned(), Value::String(key.clone()));
            prop.insert("domain".to_owned(), Value::String("#Entrypoint".to_owned()));
            prop.insert(
                "range".to_owned(),
                Value::String("hydra:Collection".to_owned()),
            );

            let mut supported = Map::new();
            supported.insert(
                "@type".to_owned(),
                Value::String("hydra:SupportedProperty".to_owned()),
            );
            supported.insert("hydra:property".to_owned(), Value::Object(prop));
            supported.insert("hydra:title".to_owned(), Value::String(key));
            supported.insert("hydra:readable".to_owned(), Value::Bool(true));
            supported.insert("hydra:writeable".to_owned(), Value::Bool(false));
            Value::Object(supported)
        })
        .collect();
    class.insert("hydra:supportedProperty".to_owned(), Value::Array(props));

    let mut get_op = Map::new();
    get_op.insert(
        "@type".to_owned(),
        Value::String("hydra:Operation".to_owned()),
    );
    get_op.insert("hydra:method".to_owned(), Value::String("GET".to_owned()));
    get_op.insert(
        "hydra:title".to_owned(),
        Value::String("Retrieves the API Entrypoint.".to_owned()),
    );
    get_op.insert(
        "returns".to_owned(),
        Value::String("#Entrypoint".to_owned()),
    );
    class.insert(
        "hydra:supportedOperation".to_owned(),
        Value::Array(vec![Value::Object(get_op)]),
    );

    Value::Object(class)
}

fn build_resource_class(resource: &ResourceMetadata) -> Value {
    let class_id = resource_class_id(resource);
    let mut class = Map::new();
    class.insert("@id".to_owned(), Value::String(class_id.clone()));
    class.insert("@type".to_owned(), Value::String("hydra:Class".to_owned()));
    class.insert(
        "hydra:title".to_owned(),
        Value::String(resource.short_name.to_owned()),
    );
    if let Some(desc) = resource.description {
        class.insert(
            "hydra:description".to_owned(),
            Value::String(desc.to_owned()),
        );
    }

    let properties: Vec<Value> = resource
        .properties
        .iter()
        .map(|prop| build_supported_property(resource, &class_id, prop))
        .collect();
    class.insert(
        "hydra:supportedProperty".to_owned(),
        Value::Array(properties),
    );

    let operations: Vec<Value> = resource
        .operations
        .iter()
        .map(|op| build_supported_operation(resource, &class_id, op))
        .collect();
    class.insert(
        "hydra:supportedOperation".to_owned(),
        Value::Array(operations),
    );

    Value::Object(class)
}

fn build_supported_property(
    resource: &ResourceMetadata,
    class_id: &str,
    prop: &PropertyMetadata,
) -> Value {
    let prop_id = prop.iri.map_or_else(
        || format!("#{}/{}", resource.short_name, prop.serialized_name),
        str::to_owned,
    );

    let mut rdf_prop = Map::new();
    rdf_prop.insert("@id".to_owned(), Value::String(prop_id));
    rdf_prop.insert(
        "@type".to_owned(),
        Value::String(match prop.relation {
            RelationKind::Iri { .. } => "hydra:Link".to_owned(),
            RelationKind::None | RelationKind::Embedded { .. } => "rdf:Property".to_owned(),
        }),
    );
    rdf_prop.insert(
        "rdfs:label".to_owned(),
        Value::String(prop.serialized_name.to_owned()),
    );
    rdf_prop.insert("domain".to_owned(), Value::String(class_id.to_owned()));
    rdf_prop.insert("range".to_owned(), Value::String(property_rdf_range(prop)));

    let mut supported = Map::new();
    supported.insert(
        "@type".to_owned(),
        Value::String("hydra:SupportedProperty".to_owned()),
    );
    supported.insert("hydra:property".to_owned(), Value::Object(rdf_prop));
    supported.insert(
        "hydra:title".to_owned(),
        Value::String(prop.serialized_name.to_owned()),
    );
    supported.insert("hydra:required".to_owned(), Value::Bool(prop.required));
    supported.insert("hydra:readable".to_owned(), Value::Bool(prop.readable));
    supported.insert("hydra:writeable".to_owned(), Value::Bool(prop.writable));
    Value::Object(supported)
}

fn build_supported_operation(
    resource: &ResourceMetadata,
    class_id: &str,
    op: &OperationMetadata,
) -> Value {
    let title = op.summary.map_or_else(
        || match op.kind {
            OperationKind::Get => format!("Retrieves a {} resource.", resource.short_name),
            OperationKind::GetCollection => {
                format!(
                    "Retrieves the collection of {} resources.",
                    resource.short_name
                )
            }
            OperationKind::Post => format!("Creates a {} resource.", resource.short_name),
            OperationKind::Put => format!("Replaces a {} resource.", resource.short_name),
            OperationKind::Patch => format!("Updates a {} resource.", resource.short_name),
            OperationKind::Delete => format!("Removes a {} resource.", resource.short_name),
            OperationKind::Custom => format!("Executes {} operation.", op.name),
        },
        str::to_owned,
    );

    let mut obj = Map::new();
    obj.insert(
        "@type".to_owned(),
        Value::String("hydra:Operation".to_owned()),
    );
    obj.insert(
        "hydra:method".to_owned(),
        Value::String(op.method.as_str().to_owned()),
    );
    obj.insert("hydra:title".to_owned(), Value::String(title));

    match op.kind {
        OperationKind::Post | OperationKind::Put | OperationKind::Patch => {
            obj.insert("expects".to_owned(), Value::String(class_id.to_owned()));
        }
        _ => {}
    }

    let returns = match op.kind {
        OperationKind::GetCollection => "hydra:Collection",
        OperationKind::Delete => "owl:Nothing",
        _ => class_id,
    };
    obj.insert("returns".to_owned(), Value::String(returns.to_owned()));
    obj.insert(
        "hydra:statusCodes".to_owned(),
        Value::Array(vec![Value::from(op.status_code.as_u16())]),
    );
    if op.deprecated {
        obj.insert("owl:deprecated".to_owned(), Value::Bool(true));
    }

    Value::Object(obj)
}

fn build_error_class() -> Value {
    let mut class = Map::new();
    class.insert("@id".to_owned(), Value::String("hydra:Error".to_owned()));
    class.insert("@type".to_owned(), Value::String("hydra:Class".to_owned()));
    class.insert("hydra:title".to_owned(), Value::String("Error".to_owned()));
    class.insert(
        "hydra:description".to_owned(),
        Value::String("A runtime error carrying RFC 9457 Problem Details fields.".to_owned()),
    );
    Value::Object(class)
}

fn build_constraint_violation_class() -> Value {
    let mut class = Map::new();
    class.insert(
        "@id".to_owned(),
        Value::String("#ConstraintViolation".to_owned()),
    );
    class.insert("@type".to_owned(), Value::String("hydra:Class".to_owned()));
    class.insert(
        "hydra:title".to_owned(),
        Value::String("ConstraintViolation".to_owned()),
    );
    class.insert(
        "hydra:description".to_owned(),
        Value::String("Validation error listing property-level constraint violations.".to_owned()),
    );
    Value::Object(class)
}

fn resource_class_id(resource: &ResourceMetadata) -> String {
    if let Some(first) = resource.jsonld_types.first() {
        (*first).to_owned()
    } else {
        format!("#{}", resource.short_name)
    }
}

fn property_rdf_range(prop: &PropertyMetadata) -> String {
    match prop.relation {
        RelationKind::Iri { target } | RelationKind::Embedded { target, .. } => {
            return format!("#{target}");
        }
        RelationKind::None => {}
    }

    match prop.property_type {
        PropertyType::String | PropertyType::Uuid | PropertyType::Iri => "xmls:string",
        PropertyType::Integer => "xmls:integer",
        PropertyType::Number => "xmls:double",
        PropertyType::Decimal => "xmls:decimal",
        PropertyType::Boolean => "xmls:boolean",
        PropertyType::DateTime => "xmls:dateTime",
        PropertyType::Array | PropertyType::Object => "rdfs:Resource",
    }
    .to_owned()
}

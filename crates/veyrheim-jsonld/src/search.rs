//! Hydra `hydra:search` (`hydra:IriTemplate`) generation from compile-time filter metadata.

use serde_json::{Map, Value};
use veyrheim_core::ResourceMetadata;

/// Builds a `hydra:IriTemplate` JSON-LD object when `metadata.filters` is non-empty.
pub fn build_hydra_search(metadata: &ResourceMetadata, collection_iri: &str) -> Option<Value> {
    if metadata.filters.is_empty() {
        return None;
    }

    let variables: Vec<&str> = metadata.filters.iter().map(|f| f.variable).collect();
    let template = format!("{collection_iri}{{?{}}}", variables.join(","));

    let mappings: Vec<Value> = metadata
        .filters
        .iter()
        .map(|f| {
            let mut m = Map::new();
            m.insert(
                "@type".to_owned(),
                Value::String("hydra:IriTemplateMapping".to_owned()),
            );
            m.insert("variable".to_owned(), Value::String(f.variable.to_owned()));
            m.insert("property".to_owned(), Value::String(f.property.to_owned()));
            m.insert("required".to_owned(), Value::Bool(f.required));
            Value::Object(m)
        })
        .collect();

    let mut search = Map::new();
    search.insert(
        "@type".to_owned(),
        Value::String("hydra:IriTemplate".to_owned()),
    );
    search.insert("hydra:template".to_owned(), Value::String(template));
    search.insert(
        "hydra:variableRepresentation".to_owned(),
        Value::String("hydra:BasicRepresentation".to_owned()),
    );
    search.insert("hydra:mapping".to_owned(), Value::Array(mappings));

    Some(Value::Object(search))
}

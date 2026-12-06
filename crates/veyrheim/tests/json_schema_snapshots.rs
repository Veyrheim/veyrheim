//! Snapshot tests for standalone JSON Schema Draft 2020-12 export.

use veyrheim::core::{
    PaginationConfig, PropertyMetadata, PropertyType, RelationKind, ResourceMetadata,
};
use veyrheim::schema::{
    SchemaTarget, build_constraint_violation_json_schema, build_hydra_error_json_schema,
    build_resource_json_schema,
};

const BOOK_METADATA: ResourceMetadata = ResourceMetadata {
    short_name: "Book",
    rust_type_name: "Book",
    base_path: "/books",
    jsonld_types: &["https://schema.org/Book"],
    description: Some("A book in the bookstore catalog."),
    tag: None,
    properties: &[
        PropertyMetadata {
            name: "id",
            serialized_name: "id",
            rust_type: "Uuid",
            property_type: PropertyType::Uuid,
            iri: None,
            readable: true,
            writable: false,
            identifier: true,
            required: false,
            nullable: false,
            sortable: false,
            relation: RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: None,
            description: None,
            example: None,
        },
        PropertyMetadata {
            name: "title",
            serialized_name: "title",
            rust_type: "String",
            property_type: PropertyType::String,
            iri: Some("https://schema.org/name"),
            readable: true,
            writable: true,
            identifier: false,
            required: true,
            nullable: false,
            sortable: true,
            relation: RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: None,
            description: None,
            example: None,
        },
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
            read_groups: &[],
            write_groups: &[],
            security: None,
            description: None,
            example: None,
        },
        PropertyMetadata {
            name: "summary",
            serialized_name: "summary",
            rust_type: "Option<String>",
            property_type: PropertyType::String,
            iri: None,
            readable: true,
            writable: true,
            identifier: false,
            required: false,
            nullable: true,
            sortable: false,
            relation: RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: None,
            description: None,
            example: None,
        },
    ],
    operations: &[],
    pagination: PaginationConfig::DEFAULT,
    filters: &[],
    default_order: &[],
    property_filter_enabled: false,
    max_depth: None,
    security: None,
    cache_headers: None,
};

#[test]
fn snapshot_json_schemas_draft_2020_12() {
    insta::assert_json_snapshot!(
        "json_schema_book_item",
        build_resource_json_schema(&BOOK_METADATA, SchemaTarget::Item)
    );
    insta::assert_json_snapshot!(
        "json_schema_book_collection",
        build_resource_json_schema(&BOOK_METADATA, SchemaTarget::Collection)
    );
    insta::assert_json_snapshot!(
        "json_schema_book_write",
        build_resource_json_schema(&BOOK_METADATA, SchemaTarget::Write)
    );
    insta::assert_json_snapshot!(
        "json_schema_book_patch",
        build_resource_json_schema(&BOOK_METADATA, SchemaTarget::Patch)
    );
    insta::assert_json_snapshot!("json_schema_hydra_error", build_hydra_error_json_schema());
    insta::assert_json_snapshot!(
        "json_schema_constraint_violation",
        build_constraint_violation_json_schema()
    );
}

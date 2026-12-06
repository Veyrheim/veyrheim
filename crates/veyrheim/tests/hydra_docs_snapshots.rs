//! Snapshot tests for Entrypoint (`/`), `/contexts/{ShortName}`, and `hydra:ApiDocumentation`
//! (`/docs.jsonld`).

use veyrheim::core::{
    HttpMethod, OperationKind, OperationMetadata, PaginationConfig, PropertyMetadata, PropertyType,
    RelationKind, ResourceMetadata, StatusCode,
};
use veyrheim::jsonld::{
    HydraDocInfo, build_api_documentation, build_constraint_violation_context_document,
    build_entrypoint, build_entrypoint_context_document, build_error_context_document,
    build_resource_context_document,
};

const AUTHOR_META: ResourceMetadata = ResourceMetadata {
    short_name: "Author",
    rust_type_name: "Author",
    base_path: "/authors",
    jsonld_types: &["https://schema.org/Person"],
    description: Some("A book author."),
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
            name: "name",
            serialized_name: "name",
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
    ],
    operations: &[OperationMetadata {
        name: "get_author_collection",
        kind: OperationKind::GetCollection,
        method: HttpMethod::Get,
        uri_template: "/authors",
        status_code: StatusCode::OK,
        provider_type: Some("AuthorCollectionProvider"),
        processor_type: None,
        summary: None,
        description: None,
        tag: None,
        deprecated: false,
        deprecation_reason: None,
        sunset: None,
        validation_groups: &["Default"],
        normalization_groups: &[],
        denormalization_groups: &[],
        uri_variables: &[],
        is_subresource: false,
        security: None,
        security_post_denormalize: None,
        security_message: None,
        has_security_fn: false,
        messenger: false,
        cache_headers: None,
    }],
    pagination: PaginationConfig::DEFAULT,
    filters: &[],
    default_order: &[],
    property_filter_enabled: false,
    max_depth: None,
    security: None,
    cache_headers: None,
};

const BOOK_META: ResourceMetadata = ResourceMetadata {
    short_name: "Book",
    rust_type_name: "Book",
    base_path: "/books",
    jsonld_types: &["https://schema.org/Book"],
    description: Some("A book in the catalog."),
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
    ],
    operations: &[
        OperationMetadata {
            name: "get_book",
            kind: OperationKind::Get,
            method: HttpMethod::Get,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: Some("BookItemProvider"),
            processor_type: None,
            summary: None,
            description: None,
            tag: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            validation_groups: &["Default"],
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: None,
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            messenger: false,
            cache_headers: None,
        },
        OperationMetadata {
            name: "post_book",
            kind: OperationKind::Post,
            method: HttpMethod::Post,
            uri_template: "/books",
            status_code: StatusCode::CREATED,
            provider_type: None,
            processor_type: Some("CreateBookProcessor"),
            summary: None,
            description: None,
            tag: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            validation_groups: &["Default"],
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: None,
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            messenger: false,
            cache_headers: None,
        },
    ],
    pagination: PaginationConfig::DEFAULT,
    filters: &[],
    default_order: &[],
    property_filter_enabled: false,
    max_depth: None,
    security: None,
    cache_headers: None,
};

#[test]
fn snapshot_hydra_entrypoint_and_contexts() {
    let resources = [&AUTHOR_META, &BOOK_META];
    insta::assert_json_snapshot!("entrypoint", build_entrypoint(&resources));
    insta::assert_json_snapshot!(
        "context_entrypoint",
        build_entrypoint_context_document(&resources, "/docs.jsonld")
    );
    insta::assert_json_snapshot!(
        "context_book",
        build_resource_context_document(&BOOK_META, "/docs.jsonld")
    );
    insta::assert_json_snapshot!(
        "context_error",
        build_error_context_document("/docs.jsonld")
    );
    insta::assert_json_snapshot!(
        "context_constraint_violation",
        build_constraint_violation_context_document("/docs.jsonld")
    );
}

#[test]
fn snapshot_hydra_api_documentation() {
    let resources = [&AUTHOR_META, &BOOK_META];
    let info = HydraDocInfo::new("Bookstore API", "/docs.jsonld")
        .with_description("JSON-LD / Hydra API generated by Veyrheim");
    insta::assert_json_snapshot!(
        "hydra_api_documentation",
        build_api_documentation(&info, &resources)
    );
}

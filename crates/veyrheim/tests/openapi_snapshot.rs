//! Snapshot test for generated OpenAPI 3.1 JSON-LD specification.

#![cfg(feature = "openapi")]

use veyrheim::core::{
    FilterKind, FilterMetadata, HttpMethod, OperationKind, OperationMetadata, PaginationConfig,
    PropertyMetadata, PropertyType, RelationKind, ResourceMetadata, SearchStrategy, StatusCode,
    UriVariableMetadata,
};
use veyrheim::openapi::{OpenApiInfo, build_openapi};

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
            iri: None,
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
            name: "get_book_collection",
            kind: OperationKind::GetCollection,
            method: HttpMethod::Get,
            uri_template: "/books",
            status_code: StatusCode::OK,
            provider_type: Some("BookCollectionProvider"),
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
            name: "get_book_author_books",
            kind: OperationKind::GetCollection,
            method: HttpMethod::Get,
            uri_template: "/authors/{author_id}/books",
            status_code: StatusCode::OK,
            provider_type: Some("AuthorBooksCollectionProvider"),
            processor_type: None,
            summary: Some("Retrieve books written by an author"),
            description: None,
            tag: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            validation_groups: &["Default"],
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[UriVariableMetadata {
                name: "author_id",
                property_type: PropertyType::Uuid,
            }],
            is_subresource: true,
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
        OperationMetadata {
            name: "put_book",
            kind: OperationKind::Put,
            method: HttpMethod::Put,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: Some("BookItemProvider"),
            processor_type: Some("UpdateBookProcessor"),
            summary: None,
            description: None,
            tag: None,
            deprecated: true,
            deprecation_reason: Some("Prefer PATCH /books/{id} for partial updates."),
            sunset: Some("Sat, 31 Dec 2026 23:59:59 GMT"),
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
            name: "patch_book",
            kind: OperationKind::Patch,
            method: HttpMethod::Patch,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: Some("BookItemProvider"),
            processor_type: Some("UpdateBookProcessor"),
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
            name: "delete_book",
            kind: OperationKind::Delete,
            method: HttpMethod::Delete,
            uri_template: "/books/{id}",
            status_code: StatusCode::NO_CONTENT,
            provider_type: Some("BookItemProvider"),
            processor_type: Some("DeleteBookProcessor"),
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
    pagination: PaginationConfig {
        items_per_page: 30,
        max_items_per_page: 100,
        client_items_per_page: true,
        partial: false,
        client_partial: true,
        cursor: false,
    },
    filters: &[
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
            variable: "order[title]",
            property: "title",
            kind: FilterKind::Order,
            required: false,
        },
    ],
    default_order: &[],
    property_filter_enabled: true,
    max_depth: None,
    security: None,
    cache_headers: None,
};

#[test]
fn snapshot_openapi_31_book_resource() {
    let info = OpenApiInfo::new("Bookstore API", "1.0.0")
        .with_description("JSON-LD / Hydra API generated by Veyrheim")
        .with_bearer_jwt_auth("bearerAuth");
    let doc = build_openapi(&info, &[&BOOK_METADATA]);
    let json = serde_json::to_value(&doc).expect("serialize openapi");
    insta::assert_json_snapshot!("openapi_book", json);
}

const CUSTOM_INPUT: veyrheim::core::DtoSchemaMetadata = veyrheim::core::DtoSchemaMetadata {
    name: "PublishInput",
    description: Some("Input payload for publish"),
    fields: &[veyrheim::core::SchemaFieldMetadata {
        name: "notify",
        serialized_name: "notify",
        property_type: PropertyType::Boolean,
        nullable: false,
        required: true,
        description: Some("Send notifications"),
        example: Some("true"),
        target_schema: None,
    }],
};

const CUSTOM_OUTPUT: veyrheim::core::DtoSchemaMetadata = veyrheim::core::DtoSchemaMetadata {
    name: "PublishOutput",
    description: None,
    fields: &[veyrheim::core::SchemaFieldMetadata {
        name: "book",
        serialized_name: "book",
        property_type: PropertyType::Iri,
        nullable: false,
        required: true,
        description: None,
        example: None,
        target_schema: Some("Article"),
    }],
};

const ARTICLE_METADATA: ResourceMetadata = ResourceMetadata {
    short_name: "Article",
    rust_type_name: "Article",
    base_path: "/articles",
    jsonld_types: &["https://schema.org/Article"],
    description: Some("An article"),
    tag: Some("Editorial"),
    properties: &[
        PropertyMetadata {
            name: "id",
            serialized_name: "id",
            rust_type: "i32",
            property_type: PropertyType::Integer,
            nullable: false,
            required: true,
            identifier: true,
            readable: true,
            writable: false,
            sortable: false,
            read_groups: &["public"],
            write_groups: &[],
            iri: None,
            description: None,
            example: Some("42"),
            relation: RelationKind::None,
            security: None,
        },
        PropertyMetadata {
            name: "tags",
            serialized_name: "tags",
            rust_type: "Vec<String>",
            property_type: PropertyType::Array,
            nullable: false,
            required: true,
            identifier: false,
            readable: true,
            writable: true,
            sortable: false,
            read_groups: &["public"],
            write_groups: &["edit"],
            iri: None,
            description: Some("Article tags"),
            example: Some(r#"["rust","api"]"#),
            relation: RelationKind::None,
            security: None,
        },
        PropertyMetadata {
            name: "meta",
            serialized_name: "meta",
            rust_type: "Option<serde_json::Value>",
            property_type: PropertyType::Object,
            nullable: true,
            required: false,
            identifier: false,
            readable: true,
            writable: true,
            sortable: false,
            read_groups: &["public"],
            write_groups: &["edit"],
            iri: None,
            description: None,
            example: Some(r#"{"featured":true}"#),
            relation: RelationKind::None,
            security: None,
        },
    ],
    operations: &[
        OperationMetadata {
            name: "list_articles",
            kind: OperationKind::GetCollection,
            method: HttpMethod::Get,
            uri_template: "/articles",
            status_code: StatusCode::OK,
            provider_type: Some("ArticleProvider"),
            processor_type: None,
            summary: None,
            description: None,
            tag: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            validation_groups: &[],
            normalization_groups: &["public"],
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
            name: "patch_article",
            kind: OperationKind::Patch,
            method: HttpMethod::Patch,
            uri_template: "/articles/{id}",
            status_code: StatusCode::OK,
            provider_type: Some("ArticleProvider"),
            processor_type: Some("ArticleProcessor"),
            summary: None,
            description: None,
            tag: None,
            deprecated: true,
            deprecation_reason: Some("Use v2"),
            sunset: Some("Sun, 01 Jan 2028 00:00:00 GMT"),
            validation_groups: &[],
            normalization_groups: &["public"],
            denormalization_groups: &["edit"],
            uri_variables: &[],
            is_subresource: false,
            security: Some(&veyrheim::core::SecurityExpr::IsAuthenticated),
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            messenger: false,
            cache_headers: None,
        },
        OperationMetadata {
            name: "publish_article",
            kind: OperationKind::Custom,
            method: HttpMethod::Post,
            uri_template: "/articles/{id}/publish",
            status_code: StatusCode::OK,
            provider_type: Some("ArticleProvider"),
            processor_type: Some("PublishProcessor"),
            summary: Some("Publish an article"),
            description: None,
            tag: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            validation_groups: &[],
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
    pagination: PaginationConfig {
        items_per_page: 20,
        max_items_per_page: 100,
        client_items_per_page: true,
        partial: false,
        client_partial: true,
        cursor: true,
    },
    filters: &[
        FilterMetadata {
            variable: "published",
            property: "published",
            kind: FilterKind::Boolean,
            required: false,
        },
        FilterMetadata {
            variable: "exists[meta]",
            property: "meta",
            kind: FilterKind::Exists,
            required: false,
        },
    ],
    default_order: &[],
    property_filter_enabled: false,
    max_depth: None,
    security: None,
    cache_headers: None,
};

#[test]
fn openapi_info_builders_group_schemas_dtos_and_filters() {
    use veyrheim::core::OperationDtoSchemas;
    use veyrheim::openapi::build_openapi_with_schemas;

    let info = OpenApiInfo::default()
        .with_api_prefix("/api")
        .with_terms_of_service("https://example.com/tos")
        .with_contact(
            Some("Team"),
            Some("https://example.com"),
            Some("api@example.com"),
        )
        .with_license("MIT", Some("https://opensource.org/licenses/MIT"))
        .with_server("https://api.example.com", Some("Production"))
        .with_tag("Editorial", Some("Editorial endpoints"))
        .with_external_docs("https://docs.example.com", Some("Full docs"))
        .with_api_key_header("apiKey", "X-API-Key")
        .hide_entrypoint();
    assert!(format!("{info:?}").contains("OpenApiInfo"));

    let dto_schemas = [OperationDtoSchemas {
        operation_name: "publish_article",
        input: Some(&CUSTOM_INPUT),
        output: Some(&CUSTOM_OUTPUT),
        has_custom_input: true,
        has_custom_output: true,
    }];

    let doc = build_openapi_with_schemas(&info, &[&ARTICLE_METADATA], &dto_schemas);
    let json = serde_json::to_value(&doc).expect("serialize");

    assert!(json["paths"].get("/api").is_none());
    assert_eq!(json["info"]["termsOfService"], "https://example.com/tos");
    assert_eq!(json["info"]["contact"]["email"], "api@example.com");
    assert_eq!(json["info"]["license"]["name"], "MIT");
    assert_eq!(json["servers"][0]["url"], "https://api.example.com");
    assert_eq!(json["tags"][0]["name"], "Editorial");
    assert_eq!(json["externalDocs"]["url"], "https://docs.example.com");
    assert!(
        json["components"]["securitySchemes"]
            .get("apiKey")
            .is_some()
    );

    let schemas = &json["components"]["schemas"];
    assert!(schemas.get("Article.public.jsonld").is_some());
    assert!(schemas.get("HydraCollection.Article.public").is_some());
    assert!(schemas.get("Article.editPatch").is_some());
    assert!(schemas.get("PublishInput").is_some());
    assert!(schemas.get("PublishOutput").is_some());
    assert_eq!(
        schemas["Article.jsonld"]["properties"]["tags"]["examples"][0],
        serde_json::json!(["rust", "api"])
    );
    assert_eq!(
        schemas["Article.jsonld"]["properties"]["meta"]["examples"][0],
        serde_json::json!({"featured": true})
    );

    let params = json["paths"]["/articles"]["get"]["parameters"]
        .as_array()
        .expect("params");
    let names: Vec<&str> = params.iter().filter_map(|p| p["name"].as_str()).collect();
    assert!(names.contains(&"cursor"));
    assert!(names.contains(&"partial"));
    assert!(names.contains(&"published"));
    assert!(names.contains(&"exists[meta]"));

    let patch_op = &json["paths"]["/articles/{id}"]["patch"];
    assert_eq!(patch_op["deprecated"], true);
    assert!(
        patch_op["responses"]["200"]["headers"]
            .get("Deprecation")
            .is_some()
    );
    assert!(
        patch_op["responses"]["200"]["headers"]
            .get("Sunset")
            .is_some()
    );
    assert!(patch_op["security"].is_array());
}

#[test]
fn openapi_entrypoint_is_omitted_by_default_and_opt_in() {
    let default_info = OpenApiInfo::new("Bookstore API", "1.0.0");
    let default_doc = build_openapi(&default_info, &[&BOOK_METADATA]);
    let default_json = serde_json::to_value(&default_doc).expect("serialize default openapi");
    assert!(default_json["paths"].get("/").is_none());
    assert!(
        default_json["components"]["schemas"]
            .get("HydraEntrypoint")
            .is_none()
    );

    let opt_in_info = OpenApiInfo::new("Bookstore API", "1.0.0").with_entrypoint();
    let opt_in_doc = build_openapi(&opt_in_info, &[&BOOK_METADATA]);
    let opt_in_json = serde_json::to_value(&opt_in_doc).expect("serialize opt-in openapi");
    assert!(opt_in_json["paths"]["/"]["get"].is_object());
    assert!(
        opt_in_json["components"]["schemas"]
            .get("HydraEntrypoint")
            .is_some()
    );

    let hidden_info = OpenApiInfo::new("Bookstore API", "1.0.0")
        .with_entrypoint()
        .hide_entrypoint();
    let hidden_doc = build_openapi(&hidden_info, &[&BOOK_METADATA]);
    let hidden_json = serde_json::to_value(&hidden_doc).expect("serialize hidden openapi");
    assert!(hidden_json["paths"].get("/").is_none());
    assert!(
        hidden_json["components"]["schemas"]
            .get("HydraEntrypoint")
            .is_none()
    );
}

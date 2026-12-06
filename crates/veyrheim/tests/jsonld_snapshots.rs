//! Snapshot tests for JSON-LD items, `hydra:Collection`, `hydra:search`, `hydra:view`,
//! `hydra:Error`, `ConstraintViolation`, sparse fieldsets, and `Embedded<T>` `max_depth`.

use serde::{Deserialize, Serialize};
use veyrheim::core::{
    ApiError, ApiResource, ConstraintViolation, Embedded, FilterKind, FilterMetadata, NoFilterable,
    NoFilters, Page, PaginationConfig, PropertyMetadata, PropertyType, QueryParams, RelationKind,
    ResourceMetadata, SearchStrategy, SingleId, ValidateResource,
};
use veyrheim::jsonld::{
    ContextMode, SerializeOptions, serialize_collection, serialize_collection_with_options,
    serialize_error, serialize_item, serialize_item_with_options,
};

#[derive(Clone, Debug)]
struct SampleAuthor {
    id: i32,
    name: String,
    mentor: Option<Embedded<SampleAuthor>>,
}

#[derive(Serialize)]
struct SampleAuthorRead {
    id: i32,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mentor: Option<Embedded<SampleAuthor>>,
}

#[derive(Deserialize)]
struct SampleAuthorWrite {
    name: String,
}

impl ValidateResource for SampleAuthor {}

impl ApiResource for SampleAuthor {
    type Id = i32;
    type UriVariables = SingleId<i32>;
    type Filterable = NoFilterable;
    type Filters = NoFilters;
    type ReadDto = SampleAuthorRead;
    type WriteDto = SampleAuthorWrite;
    type PatchDto = SampleAuthorWrite;

    const METADATA: &'static ResourceMetadata = &ResourceMetadata {
        short_name: "Author",
        rust_type_name: "SampleAuthor",
        base_path: "/authors",
        jsonld_types: &["https://schema.org/Person"],
        description: None,
        tag: None,
        properties: &[],
        operations: &[],
        pagination: PaginationConfig::DEFAULT,
        filters: &[],
        default_order: &[],
        property_filter_enabled: false,
        max_depth: Some(1),
        security: None,
        cache_headers: None,
    };

    fn id(&self) -> &Self::Id {
        &self.id
    }

    fn to_read_dto(&self) -> Self::ReadDto {
        SampleAuthorRead {
            id: self.id,
            name: self.name.clone(),
            mentor: self.mentor.clone(),
        }
    }

    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
        Ok(Self {
            id: 0,
            name: dto.name,
            mentor: None,
        })
    }

    fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
        self.name = dto.name;
        Ok(())
    }

    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
        self.name = dto.name;
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct SampleBook {
    id: i32,
    title: String,
    price_cents: i32,
}

#[derive(Serialize)]
struct SampleBookRead {
    id: i32,
    title: String,
    price_cents: i32,
}

#[derive(Deserialize)]
struct SampleBookWrite {
    title: String,
    price_cents: i32,
}

impl ValidateResource for SampleBook {}

impl ApiResource for SampleBook {
    type Id = i32;
    type UriVariables = SingleId<i32>;
    type Filterable = NoFilterable;
    type Filters = NoFilters;
    type ReadDto = SampleBookRead;
    type WriteDto = SampleBookWrite;
    type PatchDto = SampleBookWrite;

    const METADATA: &'static ResourceMetadata = &ResourceMetadata {
        short_name: "Book",
        rust_type_name: "SampleBook",
        base_path: "/books",
        jsonld_types: &["https://schema.org/Book"],
        description: Some("A book resource"),
        tag: None,
        properties: &[
            PropertyMetadata {
                name: "id",
                serialized_name: "id",
                rust_type: "i32",
                property_type: PropertyType::Integer,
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
                name: "price_cents",
                serialized_name: "price_cents",
                rust_type: "i32",
                property_type: PropertyType::Integer,
                iri: None,
                readable: true,
                writable: true,
                identifier: false,
                required: true,
                nullable: false,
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
        property_filter_enabled: true,
        max_depth: None,
        security: None,
        cache_headers: None,
    };

    fn id(&self) -> &Self::Id {
        &self.id
    }

    fn to_read_dto(&self) -> Self::ReadDto {
        SampleBookRead {
            id: self.id,
            title: self.title.clone(),
            price_cents: self.price_cents,
        }
    }

    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
        Ok(Self {
            id: 0,
            title: dto.title,
            price_cents: dto.price_cents,
        })
    }

    fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
        self.title = dto.title;
        self.price_cents = dto.price_cents;
        Ok(())
    }

    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
        self.title = dto.title;
        self.price_cents = dto.price_cents;
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct SearchableBook(SampleBook);

impl ValidateResource for SearchableBook {}

impl ApiResource for SearchableBook {
    type Id = i32;
    type UriVariables = SingleId<i32>;
    type Filterable = NoFilterable;
    type Filters = NoFilters;
    type ReadDto = SampleBookRead;
    type WriteDto = SampleBookWrite;
    type PatchDto = SampleBookWrite;

    const METADATA: &'static ResourceMetadata = &ResourceMetadata {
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
        ..*SampleBook::METADATA
    };

    fn id(&self) -> &Self::Id {
        &self.0.id
    }

    fn to_read_dto(&self) -> Self::ReadDto {
        self.0.to_read_dto()
    }

    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
        SampleBook::from_write_dto(dto).map(Self)
    }

    fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
        self.0.apply_write_dto(dto)
    }

    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
        self.0.apply_patch_dto(dto)
    }
}

#[test]
fn preserves_resource_field_declaration_order_in_serialized_jsonld() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let doc = serialize_item(&book, ContextMode::External).expect("serialize");
    let keys: Vec<&str> = doc
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec!["@context", "@id", "@type", "id", "title", "price_cents"]
    );
}

#[test]
fn snapshot_item_external_context() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let doc = serialize_item(&book, ContextMode::External).expect("serialize");
    insta::assert_json_snapshot!("item_external_context", doc);
}

#[test]
fn snapshot_item_inline_context() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let doc = serialize_item(&book, ContextMode::Inline).expect("serialize");
    insta::assert_json_snapshot!("item_inline_context", doc);
}

#[test]
fn snapshot_hydra_collection_paginated() {
    let page = Page::numbered(
        vec![
            SampleBook {
                id: 3,
                title: "Foundation".to_owned(),
                price_cents: 1599,
            },
            SampleBook {
                id: 4,
                title: "Hyperion".to_owned(),
                price_cents: 1799,
            },
        ],
        2,
        2,
        5,
    );
    let doc = serialize_collection(&page, "/books", ContextMode::External).expect("serialize");
    insta::assert_json_snapshot!("hydra_collection_paginated", doc);
}

#[test]
fn snapshot_hydra_collection_with_search_and_preserved_query() {
    let page = Page::numbered(
        vec![SearchableBook(SampleBook {
            id: 1,
            title: "Dune".to_owned(),
            price_cents: 1999,
        })],
        1,
        1,
        2,
    );
    let query = QueryParams::parse(Some("title=Dune&itemsPerPage=1&order[title]=asc"));
    let doc =
        serialize_collection_with_options(&page, "/books", &query, &SerializeOptions::default())
            .expect("serialize");
    insta::assert_json_snapshot!("hydra_collection_search_and_view", doc);
}

#[test]
fn snapshot_item_sparse_fieldset() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let sparse = vec!["title".to_owned()];
    let doc = serialize_item_with_options(
        &book,
        &SerializeOptions {
            sparse_fields: Some(&sparse),
            ..SerializeOptions::default()
        },
    )
    .expect("serialize");
    insta::assert_json_snapshot!("item_sparse_fieldset", doc);
}

#[test]
fn snapshot_embedded_max_depth_compaction() {
    let grand_mentor = SampleAuthor {
        id: 3,
        name: "Grand Mentor".to_owned(),
        mentor: None,
    };
    let mentor = SampleAuthor {
        id: 2,
        name: "Direct Mentor".to_owned(),
        mentor: Some(Embedded::loaded(grand_mentor)),
    };
    let author = SampleAuthor {
        id: 1,
        name: "Apprentice".to_owned(),
        mentor: Some(Embedded::loaded(mentor)),
    };
    // max_depth = 1 on SampleAuthor: depth 1 (`Direct Mentor`) stays inline; depth 2 (`Grand Mentor`) compacts to "/authors/3".
    let doc = serialize_item(&author, ContextMode::External).expect("serialize");
    insta::assert_json_snapshot!("embedded_max_depth_compaction", doc);
}

#[test]
fn snapshot_hydra_error_404() {
    let err = ApiError::not_found("Book 99 was not found");
    insta::assert_json_snapshot!("hydra_error_404", serialize_error(&err));
}

#[test]
fn snapshot_hydra_constraint_violation_422() {
    let err = ApiError::validation(vec![
        ConstraintViolation::new("title", "must not be empty"),
        ConstraintViolation::new("price", "must be greater than zero"),
    ]);
    insta::assert_json_snapshot!("hydra_constraint_violation_422", serialize_error(&err));
}

#[test]
fn redacts_hidden_security_properties_and_wraps_custom_dto() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let hidden = ["price_cents"];
    let doc = serialize_item_with_options(
        &book,
        &SerializeOptions {
            hidden_properties: Some(&hidden),
            ..SerializeOptions::default()
        },
    )
    .expect("serialize");
    assert_eq!(doc["title"], "Dune");
    assert!(doc.get("price_cents").is_none());

    let custom = veyrheim::jsonld::serialize_custom_dto(
        SampleBook::METADATA,
        serde_json::json!({ "discountedPrice": "15.00" }),
        ContextMode::External,
    );
    assert_eq!(custom["@context"], "/contexts/Book");
    assert_eq!(custom["@type"], "https://schema.org/Book");
    assert_eq!(custom["discountedPrice"], "15.00");
}

#[test]
fn partial_and_cursor_pagination_views_preserve_query_params() {
    let book = SampleBook {
        id: 1,
        title: "Dune".to_owned(),
        price_cents: 1999,
    };
    let query = QueryParams::parse(Some("title=Dune&page=2"));

    let single_partial = Page::partial(vec![book.clone()], 1, 10, false);
    let doc = serialize_collection_with_options(
        &single_partial,
        "/books",
        &QueryParams::default(),
        &SerializeOptions::default(),
    )
    .expect("serialize");
    assert!(doc.get("hydra:view").is_none());
    assert!(doc.get("hydra:totalItems").is_none());

    let mid_partial = Page::partial(vec![book.clone()], 2, 10, true);
    let doc = serialize_collection_with_options(
        &mid_partial,
        "/books",
        &query,
        &SerializeOptions::default(),
    )
    .expect("serialize");
    let view = &doc["hydra:view"];
    assert_eq!(view["@id"], "/books?title=Dune&page=2");
    assert_eq!(view["hydra:previous"], "/books?title=Dune&page=1");
    assert_eq!(view["hydra:next"], "/books?title=Dune&page=3");

    let empty_cursor = Page::cursor(vec![book.clone()], 10, None, None, None);
    let doc = serialize_collection_with_options(
        &empty_cursor,
        "/books",
        &QueryParams::default(),
        &SerializeOptions::default(),
    )
    .expect("serialize");
    assert!(doc.get("hydra:view").is_none());

    let cursor_query = QueryParams::parse(Some("title=Dune&cursor=cur_2"));
    let mid_cursor = Page::cursor(
        vec![book],
        10,
        Some("cur_3".to_owned()),
        Some("cur_1".to_owned()),
        None,
    );
    let doc = serialize_collection_with_options(
        &mid_cursor,
        "/books",
        &cursor_query,
        &SerializeOptions::default(),
    )
    .expect("serialize");
    let view = &doc["hydra:view"];
    assert_eq!(view["@id"], "/books?title=Dune&cursor=cur_2");
    assert_eq!(view["hydra:previous"], "/books?title=Dune&cursor=cur_1");
    assert_eq!(view["hydra:next"], "/books?title=Dune&cursor=cur_3");
}

#[test]
fn custom_dto_edge_cases_resource_type_and_join_prefix() {
    let scalar = veyrheim::jsonld::serialize_custom_dto(
        SampleBook::METADATA,
        serde_json::json!([1, 2, 3]),
        ContextMode::External,
    );
    assert_eq!(scalar, serde_json::json!([1, 2, 3]));

    let pre_ctx = veyrheim::jsonld::serialize_custom_dto(
        SampleBook::METADATA,
        serde_json::json!({ "@context": "/contexts/Custom", "ok": true }),
        ContextMode::External,
    );
    assert_eq!(pre_ctx["@context"], "/contexts/Custom");
    assert!(pre_ctx.get("@type").is_none());

    let pre_type = veyrheim::jsonld::serialize_custom_dto_with_prefix(
        SampleBook::METADATA,
        serde_json::json!({ "@type": "CustomDto", "ok": true }),
        ContextMode::External,
        "/api",
        "/api/docs.jsonld",
    );
    assert_eq!(pre_type["@context"], "/api/contexts/Book");
    assert_eq!(pre_type["@type"], "CustomDto");

    let multi_meta = ResourceMetadata {
        jsonld_types: &["https://schema.org/Book", "https://schema.org/CreativeWork"],
        ..*SampleBook::METADATA
    };
    assert_eq!(
        veyrheim::jsonld::context::build_resource_type(&multi_meta),
        serde_json::json!(["https://schema.org/Book", "https://schema.org/CreativeWork"])
    );
    let empty_meta = ResourceMetadata {
        jsonld_types: &[],
        ..*SampleBook::METADATA
    };
    assert_eq!(
        veyrheim::jsonld::context::build_resource_type(&empty_meta),
        serde_json::json!("Book")
    );

    assert_eq!(veyrheim::jsonld::join_prefix("", "/books"), "/books");
    assert_eq!(veyrheim::jsonld::join_prefix("", ""), "/");
    assert_eq!(veyrheim::jsonld::join_prefix("/api/", "/"), "/api");
    assert_eq!(veyrheim::jsonld::join_prefix("api", "books"), "/api/books");
    assert_eq!(
        veyrheim::jsonld::join_prefix("/api", "/api/books"),
        "/api/books"
    );
    assert_eq!(veyrheim::jsonld::join_prefix("/api", "/api"), "/api");
}

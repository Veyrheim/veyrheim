//! Snapshot tests for JSON-LD items, `hydra:Collection`, `hydra:Error`, and `ConstraintViolation`.

use serde::{Deserialize, Serialize};
use veyrheim_core::{
    ApiError, ApiResource, ConstraintViolation, Page, PaginationConfig, PropertyMetadata,
    PropertyType, ResourceMetadata, SingleId,
};
use veyrheim_jsonld::{ContextMode, serialize_collection, serialize_error, serialize_item};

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

impl ApiResource for SampleBook {
    type Id = i32;
    type UriVariables = SingleId<i32>;
    type ReadDto = SampleBookRead;
    type WriteDto = SampleBookWrite;
    type PatchDto = SampleBookWrite;

    const METADATA: &'static ResourceMetadata = &ResourceMetadata {
        short_name: "Book",
        rust_type_name: "SampleBook",
        base_path: "/books",
        jsonld_types: &["https://schema.org/Book"],
        description: Some("A book resource"),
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
            },
        ],
        operations: &[],
        pagination: PaginationConfig::DEFAULT,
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

    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
        self.title = dto.title;
        self.price_cents = dto.price_cents;
        Ok(())
    }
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

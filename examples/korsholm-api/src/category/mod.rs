//! `Category` resource slice: clothing departments (Outerwear, Knitwear, Shirting, Trousers, Accessories).

pub mod entity;
pub mod mapper;

use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

/// A ready-to-wear garment department in the Korsholm Atelier catalog.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Category",
    path = "/api/categories",
    types = ["https://schema.org/CategoryCode"],
    tag = "Catalog",
    provider = OrmProvider<Category>,
    processor = OrmProcessor<Category>,
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(sort_order = "asc", name = "asc"),
    cache(max_age = 60, shared_max_age = 300, public = true, etag = true),
    validate,
    operations(
        get(summary = "Retrieve a clothing category"),
        get_collection(summary = "List clothing categories"),
        post(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to create categories.",
            summary = "Create a clothing category (admin)",
        ),
        put(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to replace categories.",
            summary = "Replace a clothing category (admin)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update categories.",
            summary = "Update a clothing category (admin)",
        ),
        delete(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to delete categories.",
            summary = "Delete a clothing category (admin)",
        ),
    ),
)]
pub struct Category {
    /// Canonical UUID v7 category identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Display name of the clothing category.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name",
        example = "Outerwear"
    )]
    #[garde(length(min = 1, max = 120))]
    pub name: String,

    /// URL-friendly unique category slug.
    #[api(read, write, filter(exact), sortable, example = "outerwear")]
    #[garde(length(min = 1, max = 120))]
    pub slug: String,

    /// Editorial description shown on category landing pages.
    #[api(
        read,
        write,
        filter(exists),
        example = "Structured coats and weatherproof tailoring crafted in Copenhagen."
    )]
    pub description: Option<String>,

    /// Navigation display order (lower appears first).
    #[api(read, write, filter(numeric), sortable, example = "1")]
    #[garde(range(min = 0, max = 9999))]
    pub sort_order: i32,

    /// Optional parent category IRI for nested departments.
    #[api(read, write, filter(exists))]
    pub parent: Option<Iri<Category>>,
}

//! `Author` resource slice: API contract, SeaORM entity, mappers, providers, and processors.

pub mod entity;
pub mod mapper;
pub mod processor;
pub mod provider;

use uuid::Uuid;
use veyrheim::ApiResource;

use self::processor::{CreateAuthorProcessor, DeleteAuthorProcessor, UpdateAuthorProcessor};
use self::provider::{AuthorCollectionProvider, AuthorItemProvider};

/// Public API contract for an author resource.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Author",
    path = "/api/authors",
    types = ["https://schema.org/Person"],
    description = "An author in the bookstore catalog.",
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(name = "asc"),
    operations(
        get(provider = AuthorItemProvider),
        get_collection(provider = AuthorCollectionProvider),
        post(processor = CreateAuthorProcessor),
        put(provider = AuthorItemProvider, processor = UpdateAuthorProcessor),
        patch(provider = AuthorItemProvider, processor = UpdateAuthorProcessor),
        delete(provider = AuthorItemProvider, processor = DeleteAuthorProcessor),
    ),
)]
pub struct Author {
    /// Canonical UUID v7 author identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Author full name.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name"
    )]
    #[garde(length(min = 1, max = 160))]
    pub name: String,

    /// Optional biography.
    #[api(read, write, filter(exists))]
    pub bio: Option<String>,
}

//! `Book` resource slice: API contract, SeaORM entity, mappers, providers, and processors.

pub mod entity;
pub mod mapper;
pub mod processor;
pub mod provider;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::{ApiResource, Iri};

use crate::author::Author;

use self::processor::{
    ApplyBookDiscountProcessor, CreateBookProcessor, DeleteBookProcessor, DiscountInput,
    DiscountOutput, UpdateBookProcessor,
};
use self::provider::{AuthorBooksCollectionProvider, BookCollectionProvider, BookItemProvider};

/// Public API contract for a book resource.
///
/// Contains zero database or object-mapper attributes; all persistence and mapping is owned
/// explicitly by the `provider/`, `processor/`, and `mapper/` modules.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Book",
    path = "/api/books",
    types = ["https://schema.org/Book"],
    description = "A book available in the bookstore catalog.",
    mercure,
    cache(
        max_age = 30,
        shared_max_age = 120,
        stale_while_revalidate = 60,
        public = true,
        vary = ["Accept", "Authorization"],
        etag = true,
    ),
    property_filter,
    pagination(
        items_per_page = 30,
        max_items_per_page = 100,
        client_items_per_page = true,
        client_partial = true,
        cursor = true,
    ),
    order(title = "asc"),
    related_filter(path = "author.name", kind = "search", strategy = "partial", case_insensitive),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        put(provider = BookItemProvider, processor = UpdateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
        subresource(
            name = "author_books",
            path = "/api/authors/{author_id}/books",
            uri_variables(author_id: Uuid),
            provider = AuthorBooksCollectionProvider,
            summary = "Retrieve books written by a specific author",
        ),
        custom(
            name = "apply_discount",
            method = "POST",
            path = "/api/books/{id}/discount",
            provider = BookItemProvider,
            processor = ApplyBookDiscountProcessor,
            input = DiscountInput,
            output = DiscountOutput,
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to apply catalog discounts.",
            summary = "Apply a percentage discount to a book (ROLE_ADMIN)",
            status = 200,
        ),
    ),
)]
pub struct Book {
    /// Canonical time-ordered UUID v7 book identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Book title.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name"
    )]
    #[garde(length(min = 1, max = 255))]
    pub title: String,

    /// Retail price.
    #[api(read, write, filter(range), sortable)]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(10_000)))]
    pub price: Decimal,

    /// Optional book summary.
    #[api(read, write, filter(exists))]
    pub summary: Option<String>,

    /// Publication year.
    #[api(read, write, filter(numeric), sortable)]
    #[garde(range(min = 1400, max = 2100))]
    pub published_year: i32,

    /// IRI reference to the book's [`Author`] (for example `"/authors/019..."`).
    #[api(read, write, filter(exact), iri = "https://schema.org/author")]
    pub author: Iri<Author>,

    /// Timestamp when this book was added to the catalog.
    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}

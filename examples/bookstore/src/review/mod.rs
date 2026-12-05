//! `Review` resource slice: API contract, SeaORM entity, mappers, providers, and processors.

pub mod entity;
pub mod mapper;
pub mod processor;
pub mod provider;

use chrono::{DateTime, Utc};
use uuid::Uuid;
use veyrheim::{ApiResource, Embedded};

use crate::book::Book;

use self::processor::{CreateReviewProcessor, DeleteReviewProcessor};
use self::provider::{BookReviewsCollectionProvider, ReviewCollectionProvider, ReviewItemProvider};

/// Public API contract for a book review using `camelCase` property names and an [`Embedded<Book>`]
/// relation.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Review",
    path = "/api/reviews",
    types = ["https://schema.org/Review"],
    description = "A reader review for a book.",
    name_converter = "camel_case",
    max_depth = 1,
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(created_at = "desc"),
    operations(
        get(provider = ReviewItemProvider),
        get_collection(provider = ReviewCollectionProvider),
        post(processor = CreateReviewProcessor),
        delete(provider = ReviewItemProvider, processor = DeleteReviewProcessor),
        subresource(
            name = "book_reviews",
            path = "/api/books/{book_id}/reviews",
            uri_variables(book_id: Uuid),
            provider = BookReviewsCollectionProvider,
            summary = "Retrieve reviews for a specific book",
        ),
    ),
)]
pub struct Review {
    /// Canonical UUID v7 review identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Reviewed book (embedded inline on read, accepted as an IRI string on write).
    #[api(read, write, max_depth = 1)]
    pub book: Embedded<Book>,

    /// Reviewer display name (`reviewerName` in JSON-LD).
    #[api(read, write, filter(search = "partial", case_insensitive))]
    #[garde(length(min = 1, max = 100))]
    pub reviewer_name: String,

    /// Rating from 1 to 5 stars.
    #[api(read, write, filter(range), sortable)]
    #[garde(range(min = 1, max = 5))]
    pub rating: i32,

    /// Optional review body.
    #[api(read, write, filter(exists))]
    pub comment: Option<String>,

    /// Creation timestamp (`createdAt` in JSON-LD).
    #[api(read, filter(date), sortable)]
    pub created_at: DateTime<Utc>,
}

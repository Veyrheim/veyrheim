//! `Review` resource slice: verified garment fit and quality reviews.

pub mod entity;
pub mod handlers;
pub mod mapper;

use chrono::{DateTime, Utc};
use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::product::Product;
use crate::user::User;

use self::handlers::{CreateReviewInput, CreateReviewProcessor, ProductReviewsProvider};

/// A customer garment review including rating, fit guidance, and automatic verified-purchase badge.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Review",
    path = "/api/reviews",
    types = ["https://schema.org/Review"],
    tag = "Reviews",
    provider = OrmProvider<Review>,
    processor = OrmProcessor<Review>,
    pagination(items_per_page = 20, max_items_per_page = 100, client_items_per_page = true),
    order(created_at = "desc"),
    validate,
    operations(
        get(summary = "Retrieve a garment review"),
        get_collection(summary = "List garment reviews"),
        post(
            processor = CreateReviewProcessor,
            input = CreateReviewInput,
            security = "is_authenticated()",
            security_message = "Sign in to submit a garment review.",
            summary = "Submit a garment review",
            description = "Creates a review authored by the authenticated customer and automatically sets `verified_purchase = true` if they have a completed or active non-cancelled order containing this garment.",
        ),
        patch(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only edit your own reviews.",
            summary = "Update your garment review",
        ),
        delete(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only delete your own reviews.",
            summary = "Delete a garment review",
        ),
        subresource(
            name = "product_reviews",
            path = "/api/products/{product_id}/reviews",
            uri_variables(product_id: Uuid),
            provider = ProductReviewsProvider,
            summary = "List reviews for a specific garment",
        ),
    ),
)]
pub struct Review {
    /// Canonical UUID v7 review identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Reviewed [`Product`] IRI.
    #[api(read, filter(exact), iri = "https://schema.org/itemReviewed")]
    pub product: Iri<Product>,

    /// Authoring customer [`User`] IRI.
    #[api(read, filter(exact))]
    pub user: Iri<User>,

    /// Public display name of the reviewer.
    #[api(read, iri = "https://schema.org/author", example = "Claire Lindqvist")]
    pub author_name: String,

    /// Star rating from 1 (lowest) to 5 (highest).
    #[api(
        read,
        write,
        filter(numeric),
        sortable,
        iri = "https://schema.org/reviewRating",
        example = "5"
    )]
    #[garde(range(min = 1, max = 5))]
    pub rating: i32,

    /// Fit feedback (`runs_small`, `true_to_size`, `runs_large`).
    #[api(read, write, filter(exact), example = "true_to_size")]
    #[garde(length(min = 3, max = 32))]
    pub fit_feedback: String,

    /// Short review headline.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        example = "Impeccable drape and weight"
    )]
    #[garde(length(min = 1, max = 160))]
    pub title: String,

    /// Optional detailed review body.
    #[api(
        read,
        write,
        filter(exists),
        iri = "https://schema.org/reviewBody",
        example = "Worn through Copenhagen rain and wind — holds its shoulder line beautifully."
    )]
    pub comment: Option<String>,

    /// `true` when verified against the customer's non-cancelled order history.
    #[api(read, filter(boolean), example = "true")]
    pub verified_purchase: bool,

    /// UTC timestamp when the review was published.
    #[api(read, filter(date), sortable)]
    pub created_at: DateTime<Utc>,
}

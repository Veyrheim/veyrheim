//! `Review` API resource contract showcasing `camelCase` naming, `Embedded<Book>`, validation,
//! and `/books/{book_id}/reviews` subresource.

use chrono::{DateTime, Utc};
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use uuid::Uuid;
use veyrheim::seaorm::{SeaOrmQueryExt, SeaOrmResultExt, ensure_iri_exists, paginate};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, Embedded, ItemContext,
    ItemProvider, Page, ProcessContext, Processor,
};

use crate::entity;
use crate::resource::book::{Book, to_book};

/// Public API contract for a book review using `camelCase` property names and an [`Embedded<Book>`]
/// relation.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Review",
    path = "/reviews",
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
            path = "/books/{book_id}/reviews",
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

fn to_review(model: entity::review::Model, embedded_book: Option<entity::book::Model>) -> Review {
    let book = match embedded_book {
        Some(b) => Embedded::loaded(to_book(b)),
        None => Embedded::from_id(model.book_id),
    };
    Review {
        id: model.id,
        book,
        reviewer_name: model.reviewer_name,
        rating: model.rating,
        comment: model.comment,
        created_at: model.created_at,
    }
}

fn review_column(prop: ReviewFilterable) -> entity::review::Column {
    match prop {
        ReviewFilterable::ReviewerName => entity::review::Column::ReviewerName,
        ReviewFilterable::Rating => entity::review::Column::Rating,
        ReviewFilterable::Comment => entity::review::Column::Comment,
        ReviewFilterable::CreatedAt => entity::review::Column::CreatedAt,
    }
}

/// Loads a single [`Review`] together with its embedded [`Book`].
pub struct ReviewItemProvider {
    db: DatabaseConnection,
}

impl ReviewItemProvider {
    /// Creates a new [`ReviewItemProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl ItemProvider<Review> for ReviewItemProvider {
    async fn provide(&self, ctx: &ItemContext<Review>) -> Result<Option<Review>, ApiError> {
        let Some(model) = entity::review::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?
        else {
            return Ok(None);
        };
        let book = entity::book::Entity::find_by_id(model.book_id)
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(Some(to_review(model, book)))
    }
}

/// Loads a filtered, sorted, paginated collection of [`Review`] resources.
pub struct ReviewCollectionProvider {
    db: DatabaseConnection,
}

impl ReviewCollectionProvider {
    /// Creates a new [`ReviewCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Review> for ReviewCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Review>) -> Result<Page<Review>, ApiError> {
        let query = entity::review::Entity::find()
            .apply_filters(ctx.filters(), review_column)
            .apply_order(ctx.order(), review_column);
        paginate(query, ctx.pagination(), &self.db, |m| to_review(m, None)).await
    }
}

/// Loads all [`Review`] resources for a specific book (`/books/{book_id}/reviews`).
pub struct BookReviewsCollectionProvider {
    db: DatabaseConnection,
}

impl BookReviewsCollectionProvider {
    /// Creates a new [`BookReviewsCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Review, ReviewBookReviewsUriVariables> for BookReviewsCollectionProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Review, ReviewBookReviewsUriVariables>,
    ) -> Result<Page<Review>, ApiError> {
        let book_id = ctx.uri_variables().book_id;
        let query = entity::review::Entity::find()
            .filter(entity::review::Column::BookId.eq(book_id))
            .apply_filters(ctx.filters(), review_column)
            .apply_order(ctx.order(), review_column);
        paginate(query, ctx.pagination(), &self.db, |m| to_review(m, None)).await
    }
}

/// Persists a newly created [`Review`] and hydrates its embedded [`Book`] in the response.
pub struct CreateReviewProcessor {
    db: DatabaseConnection,
}

impl CreateReviewProcessor {
    /// Creates a new [`CreateReviewProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Review> for CreateReviewProcessor {
    async fn process(
        &self,
        review: Review,
        _ctx: &ProcessContext<Review>,
    ) -> Result<Option<Review>, ApiError> {
        let book_iri = review.book.iri();
        let book_model =
            ensure_iri_exists::<entity::book::Entity, _, _>(&book_iri, &self.db, "book").await?;

        let saved = entity::review::ActiveModel {
            id: Set(Uuid::now_v7()),
            book_id: Set(book_model.id),
            reviewer_name: Set(review.reviewer_name),
            rating: Set(review.rating),
            comment: Set(review.comment),
            created_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_review(saved, Some(book_model))))
    }
}

/// Deletes an existing [`Review`].
pub struct DeleteReviewProcessor {
    db: DatabaseConnection,
}

impl DeleteReviewProcessor {
    /// Creates a new [`DeleteReviewProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Review> for DeleteReviewProcessor {
    async fn process(
        &self,
        review: Review,
        _ctx: &ProcessContext<Review>,
    ) -> Result<Option<Review>, ApiError> {
        entity::review::Entity::delete_by_id(review.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

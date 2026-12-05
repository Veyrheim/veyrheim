//! Subresource collection provider for `/books/{book_id}/reviews`.

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use veyrheim::seaorm::{SeaOrmQueryExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page};

use crate::review::mapper::{review_column, to_review};
use crate::review::{Review, ReviewBookReviewsUriVariables, entity};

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
        let query = entity::Entity::find()
            .filter(entity::Column::BookId.eq(book_id))
            .apply_filters(ctx.filters(), review_column)
            .apply_order(ctx.order(), review_column);
        paginate(query, ctx.pagination(), &self.db, |m| to_review(m, None)).await
    }
}

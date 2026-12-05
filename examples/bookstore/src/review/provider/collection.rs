//! Collection state provider for [`Review`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::{SeaOrmQueryExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page};

use crate::review::mapper::{review_column, to_review};
use crate::review::{Review, entity};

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
        let query = entity::Entity::find()
            .apply_filters(ctx.filters(), review_column)
            .apply_order(ctx.order(), review_column);
        paginate(query, ctx.pagination(), &self.db, |m| to_review(m, None)).await
    }
}

//! Delete processor for [`Review`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::review::{Review, entity};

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
        entity::Entity::delete_by_id(review.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

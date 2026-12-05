//! Delete processor for [`Review`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::review::{Review, entity};

/// Deletes an existing [`Review`].
#[processor(db: DatabaseConnection)]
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

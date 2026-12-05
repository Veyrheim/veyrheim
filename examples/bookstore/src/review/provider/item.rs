//! Single-item state provider for [`Review`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ItemContext, ItemProvider};

use crate::book;
use crate::review::mapper::to_review;
use crate::review::{Review, entity};

/// Loads a single [`Review`] together with its embedded [`crate::book::Book`].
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
        let Some(model) = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?
        else {
            return Ok(None);
        };
        let book_model = book::entity::Entity::find_by_id(model.book_id)
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(Some(to_review(model, book_model)))
    }
}

//! Single-item state provider for [`Author`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ItemContext, ItemProvider, provider};

use crate::author::mapper::to_author;
use crate::author::{Author, entity};

/// Loads a single [`Author`] by UUID v7 identifier.
#[provider(db: DatabaseConnection)]
impl ItemProvider<Author> for AuthorItemProvider {
    async fn provide(&self, ctx: &ItemContext<Author>) -> Result<Option<Author>, ApiError> {
        let model = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_author))
    }
}

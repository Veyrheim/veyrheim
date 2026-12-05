//! Single-item state provider for [`Book`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ItemContext, ItemProvider, provider};

use crate::book::mapper::to_book;
use crate::book::{Book, entity};

/// Loads a single [`Book`] by UUID v7 identifier from SeaORM.
#[provider(db: DatabaseConnection)]
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        let model = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_book))
    }
}

//! Single-item state provider for [`Book`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ItemContext, ItemProvider};

use crate::book::mapper::to_book;
use crate::book::{Book, entity};

/// Loads a single [`Book`] by UUID v7 identifier from SeaORM.
pub struct BookItemProvider {
    db: DatabaseConnection,
}

impl BookItemProvider {
    /// Creates a new [`BookItemProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        let model = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_book))
    }
}

//! Delete processor for [`Book`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::book::{Book, entity};

/// Deletes an existing [`Book`] from SeaORM.
pub struct DeleteBookProcessor {
    db: DatabaseConnection,
}

impl DeleteBookProcessor {
    /// Creates a new [`DeleteBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for DeleteBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        entity::Entity::delete_by_id(book.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

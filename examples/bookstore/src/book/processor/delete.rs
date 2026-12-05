//! Delete processor for [`Book`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::book::{Book, entity};

/// Deletes an existing [`Book`] from the database.
#[processor(db: DatabaseConnection)]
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

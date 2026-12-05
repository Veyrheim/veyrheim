//! Delete processor for [`Author`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::author::{Author, entity};

/// Deletes an existing [`Author`].
#[processor(db: DatabaseConnection)]
impl Processor<Author> for DeleteAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        _ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        entity::Entity::delete_by_id(author.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

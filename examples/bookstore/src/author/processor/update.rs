//! Update (`PUT` / `PATCH`) processor for [`Author`].

use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::author::mapper::to_author;
use crate::author::{Author, entity};

/// Persists updates (`PUT` / `PATCH`) to an existing [`Author`].
#[processor(db: DatabaseConnection)]
impl Processor<Author> for UpdateAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        let id = ctx.previous_data().map_or(author.id, |prev| prev.id);
        let updated = entity::ActiveModel {
            id: Set(id),
            name: Set(author.name),
            bio: Set(author.bio),
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_author(updated)))
    }
}

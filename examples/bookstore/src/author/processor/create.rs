//! Create processor for [`Author`].

use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use uuid::Uuid;
use veyrheim::seaorm::SeaOrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::author::mapper::to_author;
use crate::author::{Author, entity};

/// Persists a newly created [`Author`] with a UUID v7 primary key.
pub struct CreateAuthorProcessor {
    db: DatabaseConnection,
}

impl CreateAuthorProcessor {
    /// Creates a new [`CreateAuthorProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Author> for CreateAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        _ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(author.name),
            bio: Set(author.bio),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_author(saved)))
    }
}

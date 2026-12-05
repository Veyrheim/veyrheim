//! Update (`PUT` / `PATCH`) processor for [`Book`].

use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use veyrheim::seaorm::{SeaOrmResultExt, ensure_iri_exists};
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::author;
use crate::book::mapper::to_book;
use crate::book::{Book, entity};

/// Persists updates (`PUT` / `PATCH`) to an existing [`Book`], preserving non-writable fields.
pub struct UpdateBookProcessor {
    db: DatabaseConnection,
}

impl UpdateBookProcessor {
    /// Creates a new [`UpdateBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for UpdateBookProcessor {
    async fn process(
        &self,
        book: Book,
        ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        ensure_iri_exists::<author::entity::Entity, _, _>(&book.author, &self.db, "author").await?;

        let (id, published_at) = ctx
            .previous_data()
            .map_or((book.id, book.published_at), |prev| {
                (prev.id, prev.published_at)
            });

        let updated = entity::ActiveModel {
            id: Set(id),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
            author_id: Set(*book.author.id()),
            published_at: Set(published_at),
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_book(updated)))
    }
}

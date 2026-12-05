//! Create processor for [`Book`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use uuid::Uuid;
use veyrheim::seaorm::{SeaOrmResultExt, ensure_iri_exists};
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::author;
use crate::book::mapper::to_book;
use crate::book::{Book, entity};

/// Persists a newly created [`Book`] via SeaORM, validating that its author IRI exists and
/// generating a fresh UUID v7 primary key.
pub struct CreateBookProcessor {
    db: DatabaseConnection,
}

impl CreateBookProcessor {
    /// Creates a new [`CreateBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for CreateBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        ensure_iri_exists::<author::entity::Entity, _, _>(&book.author, &self.db, "author").await?;

        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
            author_id: Set(*book.author.id()),
            published_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_book(saved)))
    }
}

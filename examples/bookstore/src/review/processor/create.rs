//! Create processor for [`Review`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use uuid::Uuid;
use veyrheim::seaorm::{SeaOrmResultExt, ensure_iri_exists};
use veyrheim::{ApiError, ProcessContext, Processor};

use crate::book;
use crate::review::mapper::to_review;
use crate::review::{Review, entity};

/// Persists a newly created [`Review`] and hydrates its embedded [`crate::book::Book`] in the
/// response.
pub struct CreateReviewProcessor {
    db: DatabaseConnection,
}

impl CreateReviewProcessor {
    /// Creates a new [`CreateReviewProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Review> for CreateReviewProcessor {
    async fn process(
        &self,
        review: Review,
        _ctx: &ProcessContext<Review>,
    ) -> Result<Option<Review>, ApiError> {
        let book_iri = review.book.iri();
        let book_model =
            ensure_iri_exists::<book::entity::Entity, _, _>(&book_iri, &self.db, "book").await?;

        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            book_id: Set(book_model.id),
            reviewer_name: Set(review.reviewer_name),
            rating: Set(review.rating),
            comment: Set(review.comment),
            created_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_review(saved, Some(book_model))))
    }
}

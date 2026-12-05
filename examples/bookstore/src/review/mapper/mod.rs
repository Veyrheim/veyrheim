//! Explicit mapping between SeaORM `reviews` models/columns and the [`Review`] API resource.

use veyrheim::Embedded;

use crate::book;
use crate::book::mapper::to_book;
use crate::review::{Review, ReviewFilterable, entity};

/// Maps a SeaORM [`entity::Model`] (and optional loaded book) into a [`Review`] API resource.
pub fn to_review(model: entity::Model, embedded_book: Option<book::entity::Model>) -> Review {
    let book = match embedded_book {
        Some(b) => Embedded::loaded(to_book(b)),
        None => Embedded::from_id(model.book_id),
    };
    Review {
        id: model.id,
        book,
        reviewer_name: model.reviewer_name,
        rating: model.rating,
        comment: model.comment,
        created_at: model.created_at,
    }
}

/// Exhaustive compile-time mapping from [`ReviewFilterable`] to SeaORM `reviews` columns.
pub const fn review_column(prop: ReviewFilterable) -> entity::Column {
    match prop {
        ReviewFilterable::ReviewerName => entity::Column::ReviewerName,
        ReviewFilterable::Rating => entity::Column::Rating,
        ReviewFilterable::Comment => entity::Column::Comment,
        ReviewFilterable::CreatedAt => entity::Column::CreatedAt,
    }
}

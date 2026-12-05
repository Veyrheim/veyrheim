//! Explicit mapping between ORM `books` models/columns and the [`Book`] API resource.

use sea_orm::IntoSimpleExpr;
use sea_orm::sea_query::SimpleExpr;
use veyrheim::Iri;

use crate::author;
use crate::book::{Book, BookFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Book`] API resource.
pub fn to_book(model: entity::Model) -> Book {
    Book {
        id: model.id,
        title: model.title,
        price: model.price.normalize(),
        summary: model.summary,
        published_year: model.published_year,
        author: Iri::from_id(model.author_id),
        published_at: model.published_at,
    }
}

/// Exhaustive compile-time property → ORM column mapping.
///
/// Adding any new `filter(...)`, `sortable`, or `related_filter(...)` attribute on [`Book`] causes
/// a compile error here until explicitly mapped.
pub fn book_column(prop: BookFilterable) -> SimpleExpr {
    match prop {
        BookFilterable::Title => entity::Column::Title.into_simple_expr(),
        BookFilterable::Price => entity::Column::Price.into_simple_expr(),
        BookFilterable::Summary => entity::Column::Summary.into_simple_expr(),
        BookFilterable::PublishedYear => entity::Column::PublishedYear.into_simple_expr(),
        BookFilterable::Author => entity::Column::AuthorId.into_simple_expr(),
        BookFilterable::PublishedAt => entity::Column::PublishedAt.into_simple_expr(),
        BookFilterable::AuthorName => author::entity::Column::Name.into_simple_expr(),
    }
}

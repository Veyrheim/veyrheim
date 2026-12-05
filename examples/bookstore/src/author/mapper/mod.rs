//! Explicit mapping between ORM `authors` models/columns and the [`Author`] API resource.

use crate::author::{Author, AuthorFilterable, entity};

/// Maps an ORM [`entity::Model`] into an [`Author`] API resource.
pub fn to_author(model: entity::Model) -> Author {
    Author {
        id: model.id,
        name: model.name,
        bio: model.bio,
    }
}

/// Exhaustive compile-time mapping from [`AuthorFilterable`] to ORM `authors` columns.
pub const fn author_column(prop: AuthorFilterable) -> entity::Column {
    match prop {
        AuthorFilterable::Name => entity::Column::Name,
        AuthorFilterable::Bio => entity::Column::Bio,
    }
}

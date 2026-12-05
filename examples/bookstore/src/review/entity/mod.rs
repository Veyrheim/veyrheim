//! SeaORM entity for the `reviews` table.

use chrono::{DateTime, Utc};
use sea_orm::entity::prelude::*;

/// Database row model for a book review with a UUID v7 primary key.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "reviews")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Foreign key to `books.id`.
    pub book_id: Uuid,
    /// Reviewer display name.
    pub reviewer_name: String,
    /// Rating from 1 to 5.
    pub rating: i32,
    /// Optional review body.
    pub comment: Option<String>,
    /// Timestamp when the review was created.
    pub created_at: DateTime<Utc>,
}

/// Relations for `reviews`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Each review belongs to one book.
    #[sea_orm(
        belongs_to = "crate::book::entity::Entity",
        from = "Column::BookId",
        to = "crate::book::entity::Column::Id"
    )]
    Book,
}

impl Related<crate::book::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Book.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

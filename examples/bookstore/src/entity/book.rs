//! SeaORM entity for the `books` table.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for a book using a time-ordered UUID v7 primary key.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "books")]
pub struct Model {
    /// Time-ordered UUID v7 primary key generated in the write processor.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Book title.
    pub title: String,
    /// Book price in store currency.
    pub price: Decimal,
    /// Optional synopsis.
    pub summary: Option<String>,
    /// Four-digit publication year.
    pub published_year: i32,
    /// Foreign key to `authors.id`.
    pub author_id: Uuid,
    /// Timestamp when the book was published in the catalog.
    pub published_at: DateTime<Utc>,
}

/// Relations for `books`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Each book belongs to one author.
    #[sea_orm(
        belongs_to = "super::author::Entity",
        from = "Column::AuthorId",
        to = "super::author::Column::Id"
    )]
    Author,
    /// Each book can have many reviews.
    #[sea_orm(has_many = "super::review::Entity")]
    Reviews,
}

impl Related<super::author::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Author.def()
    }
}

impl Related<super::review::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Reviews.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

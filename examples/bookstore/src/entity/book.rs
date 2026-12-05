//! SeaORM entity for the `books` table.

use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for a book.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "books")]
pub struct Model {
    /// Auto-incrementing primary key.
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Book title.
    pub title: String,
    /// Book price in store currency.
    pub price: Decimal,
    /// Optional synopsis.
    pub summary: Option<String>,
    /// Four-digit publication year.
    pub published_year: i32,
}

/// Entity relations (expanded in Phase 2 with `Author` and `Review`).
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

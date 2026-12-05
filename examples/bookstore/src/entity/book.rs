//! SeaORM entity for the `books` table.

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
}

/// Entity relations (expanded in Phase 2 with `Author` and `Review`).
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

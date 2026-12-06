//! ORM entity for the `reviews` table.

use chrono::{DateTime, Utc};
use sea_orm::entity::prelude::*;

/// Database row model for [`super::Review`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "reviews")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// `product_id` column.
    pub product_id: Uuid,
    /// `user_id` column.
    pub user_id: Uuid,
    /// `author_name` column.
    pub author_name: String,
    /// `rating` column.
    pub rating: i32,
    /// `fit_feedback` column.
    pub fit_feedback: String,
    /// `title` column.
    pub title: String,
    /// `comment` column.
    pub comment: Option<String>,
    /// `verified_purchase` column.
    pub verified_purchase: bool,
    /// `created_at` column.
    pub created_at: DateTime<Utc>,
}

/// Relations for `reviews`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

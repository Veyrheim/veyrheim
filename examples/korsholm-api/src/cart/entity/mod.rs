//! ORM entity for the `carts` table.

use chrono::{DateTime, Utc};
use sea_orm::entity::prelude::*;

/// Database row model for [`super::Cart`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "carts")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// `user_id` column.
    pub user_id: Uuid,
    /// `currency` column.
    pub currency: String,
    /// `promo_code` column.
    pub promo_code: Option<String>,
    /// `status` column.
    pub status: String,
    /// `updated_at` column.
    pub updated_at: DateTime<Utc>,
}

/// Relations for `carts`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

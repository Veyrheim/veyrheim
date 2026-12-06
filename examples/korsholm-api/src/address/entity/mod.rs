//! ORM entity for the `addresses` table.

use sea_orm::entity::prelude::*;

/// Database row model for [`super::Address`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "addresses")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// `user_id` column.
    pub user_id: Uuid,
    /// `label` column.
    pub label: String,
    /// `recipient_name` column.
    pub recipient_name: String,
    /// `line1` column.
    pub line1: String,
    /// `line2` column.
    pub line2: Option<String>,
    /// `city` column.
    pub city: String,
    /// `postal_code` column.
    pub postal_code: String,
    /// `country_code` column.
    pub country_code: String,
    /// `phone` column.
    pub phone: Option<String>,
    /// `is_default` column.
    pub is_default: bool,
}

/// Relations for `addresses`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

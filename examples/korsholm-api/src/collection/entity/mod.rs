//! ORM entity for the `collections` table.

use chrono::{DateTime, Utc};
use sea_orm::entity::prelude::*;

/// Database row model for [`super::Collection`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "collections")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// `name` column.
    pub name: String,
    /// `slug` column.
    #[sea_orm(unique)]
    pub slug: String,
    /// `season` column.
    pub season: String,
    /// `description` column.
    pub description: Option<String>,
    /// `is_active` column.
    pub is_active: bool,
    /// `launched_at` column.
    pub launched_at: DateTime<Utc>,
}

/// Relations for `collections`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

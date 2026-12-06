//! ORM entity for the `categories` table.

use sea_orm::entity::prelude::*;

/// Database row model for [`super::Category`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "categories")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// `name` column.
    pub name: String,
    /// `slug` column.
    #[sea_orm(unique)]
    pub slug: String,
    /// `description` column.
    pub description: Option<String>,
    /// `sort_order` column.
    pub sort_order: i32,
    /// `parent_id` column.
    pub parent_id: Option<Uuid>,
}

/// Relations for `categories`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

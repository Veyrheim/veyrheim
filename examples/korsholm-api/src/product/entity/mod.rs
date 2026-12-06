//! ORM entity for the `products` table.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::Product`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "products")]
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
    pub description: String,
    /// `composition` column.
    pub composition: String,
    /// `care_instructions` column.
    pub care_instructions: Option<String>,
    /// `base_price` column.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub base_price: Decimal,
    /// `currency` column.
    pub currency: String,
    /// `fit` column.
    pub fit: String,
    /// `gender` column.
    pub gender: String,
    /// `is_featured` column.
    pub is_featured: bool,
    /// `is_active` column.
    pub is_active: bool,
    /// `category_id` foreign key.
    pub category_id: Uuid,
    /// Optional `collection_id` foreign key.
    pub collection_id: Option<Uuid>,
    /// `created_at` timestamp.
    pub created_at: DateTime<Utc>,
}

/// Relations for `products`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Owning clothing category.
    #[sea_orm(
        belongs_to = "crate::category::entity::Entity",
        from = "Column::CategoryId",
        to = "crate::category::entity::Column::Id"
    )]
    Category,
    /// Optional seasonal collection.
    #[sea_orm(
        belongs_to = "crate::collection::entity::Entity",
        from = "Column::CollectionId",
        to = "crate::collection::entity::Column::Id"
    )]
    Collection,
}

impl Related<crate::category::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Category.def()
    }
}

impl Related<crate::collection::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Collection.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

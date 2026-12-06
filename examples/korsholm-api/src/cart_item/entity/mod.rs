//! ORM entity for the `cart_items` table.

use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::CartItem`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "cart_items")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Owning `cart_id` foreign key.
    pub cart_id: Uuid,
    /// Referenced `variant_id` foreign key.
    pub variant_id: Uuid,
    /// Requested quantity.
    pub quantity: i32,
    /// Snapshotted unit selling price.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub unit_price: Decimal,
}

/// Relations for `cart_items`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Owning shopping cart.
    #[sea_orm(
        belongs_to = "crate::cart::entity::Entity",
        from = "Column::CartId",
        to = "crate::cart::entity::Column::Id"
    )]
    Cart,
    /// Selected product variant.
    #[sea_orm(
        belongs_to = "crate::product_variant::entity::Entity",
        from = "Column::VariantId",
        to = "crate::product_variant::entity::Column::Id"
    )]
    ProductVariant,
}

impl Related<crate::cart::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Cart.def()
    }
}

impl Related<crate::product_variant::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProductVariant.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

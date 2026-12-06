//! ORM entity for the `order_items` table.

use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::OrderItem`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "order_items")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Owning `order_id` foreign key.
    pub order_id: Uuid,
    /// Purchased `variant_id` foreign key.
    pub variant_id: Uuid,
    /// Garment display name snapshot.
    pub product_name: String,
    /// SKU snapshot.
    pub sku: String,
    /// Size snapshot.
    pub size: String,
    /// Colorway snapshot.
    pub color: String,
    /// Quantity purchased.
    pub quantity: i32,
    /// Unit selling price snapshot.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub unit_price: Decimal,
    /// Line total snapshot.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub line_total: Decimal,
}

/// Relations for `order_items`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Owning customer order.
    #[sea_orm(
        belongs_to = "crate::order::entity::Entity",
        from = "Column::OrderId",
        to = "crate::order::entity::Column::Id"
    )]
    Order,
    /// Purchased SKU variant.
    #[sea_orm(
        belongs_to = "crate::product_variant::entity::Entity",
        from = "Column::VariantId",
        to = "crate::product_variant::entity::Column::Id"
    )]
    ProductVariant,
}

impl Related<crate::order::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Order.def()
    }
}

impl Related<crate::product_variant::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ProductVariant.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

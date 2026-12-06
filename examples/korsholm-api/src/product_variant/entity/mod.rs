//! ORM entity for the `product_variants` table.

use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::ProductVariant`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "product_variants")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Owning `product_id` foreign key.
    pub product_id: Uuid,
    /// Unique SKU identifier.
    #[sea_orm(unique)]
    pub sku: String,
    /// Size code.
    pub size: String,
    /// Color name.
    pub color: String,
    /// Hex color swatch.
    pub color_hex: String,
    /// Current selling price.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub price: Decimal,
    /// Optional pre-discount comparison price.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub compare_at_price: Option<Decimal>,
    /// Units available for sale.
    pub stock_quantity: i32,
    /// Whether this variant is active.
    pub is_active: bool,
}

/// Relations for `product_variants`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Owning garment product.
    #[sea_orm(
        belongs_to = "crate::product::entity::Entity",
        from = "Column::ProductId",
        to = "crate::product::entity::Column::Id"
    )]
    Product,
}

impl Related<crate::product::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Product.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

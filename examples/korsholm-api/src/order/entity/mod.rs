//! ORM entity for the `orders` table.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::Order`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "orders")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Unique customer-facing order number.
    #[sea_orm(unique)]
    pub order_number: String,
    /// Owning customer `user_id` foreign key.
    pub user_id: Uuid,
    /// Destination `shipping_address_id` foreign key.
    pub shipping_address_id: Uuid,
    /// Fulfillment status string.
    pub status: String,
    /// Pre-discount merchandise subtotal.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub subtotal: Decimal,
    /// Applied promo discount.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub discount_amount: Decimal,
    /// Shipping fee.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub shipping_amount: Decimal,
    /// VAT amount.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub tax_amount: Decimal,
    /// Final total charged.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub total_amount: Decimal,
    /// ISO currency code.
    pub currency: String,
    /// Redeemed promo code.
    pub promo_code: Option<String>,
    /// Optional carrier tracking number.
    pub tracking_number: Option<String>,
    /// Staff-only internal notes.
    pub internal_notes: Option<String>,
    /// Placement UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Relations for `orders`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Owning customer.
    #[sea_orm(
        belongs_to = "crate::user::entity::Entity",
        from = "Column::UserId",
        to = "crate::user::entity::Column::Id"
    )]
    User,
    /// Shipping address.
    #[sea_orm(
        belongs_to = "crate::address::entity::Entity",
        from = "Column::ShippingAddressId",
        to = "crate::address::entity::Column::Id"
    )]
    Address,
}

impl Related<crate::user::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl Related<crate::address::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Address.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

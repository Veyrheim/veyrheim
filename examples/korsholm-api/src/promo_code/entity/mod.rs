//! ORM entity for the `promo_codes` table.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sea_orm::entity::prelude::*;

/// Database row model for [`super::PromoCode`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "promo_codes")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Unique uppercase promo code.
    #[sea_orm(unique)]
    pub code: String,
    /// Promotion description.
    pub description: String,
    /// `"percentage"` or `"fixed"`.
    pub discount_type: String,
    /// Discount rate or fixed value.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub discount_value: Decimal,
    /// Minimum subtotal threshold.
    #[sea_orm(column_type = "Decimal(Some((19, 4)))")]
    pub min_order_amount: Decimal,
    /// Optional global usage limit.
    pub max_uses: Option<i32>,
    /// Current redemption counter.
    pub used_count: i32,
    /// Whether this promo code is enabled.
    pub is_active: bool,
    /// Optional UTC expiration timestamp.
    pub expires_at: Option<DateTime<Utc>>,
}

/// Relations for `promo_codes`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

//! Explicit mapping between ORM models/columns and [`PromoCode`].

use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::ApiError;
use veyrheim::orm::{OrmMutableResource, OrmResource};

use super::{PromoCode, PromoCodeFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`PromoCode`] API resource.
pub fn to_promo_code(model: entity::Model) -> PromoCode {
    PromoCode {
        id: model.id,
        code: model.code,
        description: model.description,
        discount_type: model.discount_type,
        discount_value: crate::cart::summary::money(model.discount_value),
        min_order_amount: crate::cart::summary::money(model.min_order_amount),
        max_uses: model.max_uses,
        used_count: model.used_count,
        is_active: model.is_active,
        expires_at: model.expires_at,
    }
}

/// Exhaustive compile-time mapping from [`PromoCodeFilterable`] to ORM columns.
pub const fn promo_code_column(prop: PromoCodeFilterable) -> entity::Column {
    match prop {
        PromoCodeFilterable::Code => entity::Column::Code,
        PromoCodeFilterable::Description => entity::Column::Description,
        PromoCodeFilterable::DiscountType => entity::Column::DiscountType,
        PromoCodeFilterable::DiscountValue => entity::Column::DiscountValue,
        PromoCodeFilterable::MinOrderAmount => entity::Column::MinOrderAmount,
        PromoCodeFilterable::MaxUses => entity::Column::MaxUses,
        PromoCodeFilterable::UsedCount => entity::Column::UsedCount,
        PromoCodeFilterable::IsActive => entity::Column::IsActive,
        PromoCodeFilterable::ExpiresAt => entity::Column::ExpiresAt,
    }
}

impl OrmResource for PromoCode {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: PromoCodeFilterable) -> entity::Column {
        promo_code_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_promo_code(model)
    }
}

impl OrmMutableResource for PromoCode {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            code: Set(self.code.trim().to_ascii_uppercase()),
            description: Set(self.description),
            discount_type: Set(self.discount_type),
            discount_value: Set(self.discount_value),
            min_order_amount: Set(self.min_order_amount),
            max_uses: Set(self.max_uses),
            used_count: Set(0),
            is_active: Set(self.is_active),
            expires_at: Set(self.expires_at),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            code: Set(self.code.trim().to_ascii_uppercase()),
            description: Set(self.description),
            discount_type: Set(self.discount_type),
            discount_value: Set(self.discount_value),
            min_order_amount: Set(self.min_order_amount),
            max_uses: Set(self.max_uses),
            used_count: Set(self.used_count),
            is_active: Set(self.is_active),
            expires_at: Set(self.expires_at),
        })
    }
}

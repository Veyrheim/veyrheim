//! Owner-scoped ORM mapping for [`Order`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, CollectionContext, Iri};

use crate::jwt_authenticator::is_admin;

use super::{Order, OrderFilterable, entity};

/// Maps an ORM [`entity::Model`] into an [`Order`] API resource.
pub fn to_order(model: entity::Model) -> Order {
    Order {
        id: model.id,
        order_number: model.order_number,
        user: Iri::from_id(model.user_id),
        shipping_address: Iri::from_id(model.shipping_address_id),
        status: model.status,
        subtotal: crate::cart::summary::money(model.subtotal),
        discount_amount: crate::cart::summary::money(model.discount_amount),
        shipping_amount: crate::cart::summary::money(model.shipping_amount),
        tax_amount: crate::cart::summary::money(model.tax_amount),
        total_amount: crate::cart::summary::money(model.total_amount),
        currency: model.currency,
        promo_code: model.promo_code,
        tracking_number: model.tracking_number,
        internal_notes: model.internal_notes,
        created_at: model.created_at,
    }
}

/// Exhaustive compile-time mapping from [`OrderFilterable`] to ORM columns.
pub const fn order_column(prop: OrderFilterable) -> entity::Column {
    match prop {
        OrderFilterable::OrderNumber => entity::Column::OrderNumber,
        OrderFilterable::User => entity::Column::UserId,
        OrderFilterable::ShippingAddress => entity::Column::ShippingAddressId,
        OrderFilterable::Status => entity::Column::Status,
        OrderFilterable::Subtotal => entity::Column::Subtotal,
        OrderFilterable::DiscountAmount => entity::Column::DiscountAmount,
        OrderFilterable::ShippingAmount => entity::Column::ShippingAmount,
        OrderFilterable::TaxAmount => entity::Column::TaxAmount,
        OrderFilterable::TotalAmount => entity::Column::TotalAmount,
        OrderFilterable::Currency => entity::Column::Currency,
        OrderFilterable::PromoCode => entity::Column::PromoCode,
        OrderFilterable::TrackingNumber => entity::Column::TrackingNumber,
        OrderFilterable::CreatedAt => entity::Column::CreatedAt,
    }
}

impl OrmResource for Order {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: OrderFilterable) -> entity::Column {
        order_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_order(model)
    }

    fn base_query(ctx: &CollectionContext<Self>) -> Select<Self::Entity> {
        let query = entity::Entity::find();
        if is_admin(ctx.user()) {
            return query;
        }
        let caller_id = ctx
            .user()
            .and_then(|u| Uuid::parse_str(u.subject()).ok())
            .unwrap_or_else(Uuid::nil);
        query.filter(entity::Column::UserId.eq(caller_id))
    }
}

impl OrmMutableResource for Order {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            order_number: Set(self.order_number),
            user_id: Set(self.user.into_id()),
            shipping_address_id: Set(self.shipping_address.into_id()),
            status: Set(self.status),
            subtotal: Set(self.subtotal),
            discount_amount: Set(self.discount_amount),
            shipping_amount: Set(self.shipping_amount),
            tax_amount: Set(self.tax_amount),
            total_amount: Set(self.total_amount),
            currency: Set(self.currency),
            promo_code: Set(self.promo_code),
            tracking_number: Set(self.tracking_number),
            internal_notes: Set(self.internal_notes),
            created_at: Set(Utc::now()),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            tracking_number: Set(self.tracking_number),
            internal_notes: Set(self.internal_notes),
            ..Default::default()
        })
    }
}

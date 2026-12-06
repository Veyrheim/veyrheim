//! Owner-scoped ORM mapping for [`OrderItem`].

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};
use uuid::Uuid;
use veyrheim::orm::OrmResource;
use veyrheim::{CollectionContext, Iri};

use crate::jwt_authenticator::is_admin;
use crate::order;

use super::{OrderItem, OrderItemFilterable, entity};

/// Maps an ORM [`entity::Model`] into an [`OrderItem`] API resource.
pub fn to_order_item(model: entity::Model) -> OrderItem {
    OrderItem {
        id: model.id,
        order: Iri::from_id(model.order_id),
        variant: Iri::from_id(model.variant_id),
        product_name: model.product_name,
        sku: model.sku,
        size: model.size,
        color: model.color,
        quantity: model.quantity,
        unit_price: crate::cart::summary::money(model.unit_price),
        line_total: crate::cart::summary::money(model.line_total),
    }
}

/// Exhaustive compile-time mapping from [`OrderItemFilterable`] to ORM columns.
pub const fn order_item_column(prop: OrderItemFilterable) -> entity::Column {
    match prop {
        OrderItemFilterable::Order => entity::Column::OrderId,
        OrderItemFilterable::Variant => entity::Column::VariantId,
        OrderItemFilterable::ProductName => entity::Column::ProductName,
        OrderItemFilterable::Sku => entity::Column::Sku,
        OrderItemFilterable::Size => entity::Column::Size,
        OrderItemFilterable::Color => entity::Column::Color,
        OrderItemFilterable::Quantity => entity::Column::Quantity,
        OrderItemFilterable::UnitPrice => entity::Column::UnitPrice,
        OrderItemFilterable::LineTotal => entity::Column::LineTotal,
    }
}

impl OrmResource for OrderItem {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: OrderItemFilterable) -> entity::Column {
        order_item_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_order_item(model)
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
        query
            .inner_join(order::entity::Entity)
            .filter(order::entity::Column::UserId.eq(caller_id))
    }
}

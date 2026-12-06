//! Owner-scoped ORM mapping for [`CartItem`].

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};
use uuid::Uuid;
use veyrheim::orm::OrmResource;
use veyrheim::{CollectionContext, Iri};

use crate::cart;
use crate::jwt_authenticator::is_admin;

use super::{CartItem, CartItemFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`CartItem`] API resource.
pub fn to_cart_item(model: entity::Model) -> CartItem {
    CartItem {
        id: model.id,
        cart: Iri::from_id(model.cart_id),
        variant: Iri::from_id(model.variant_id),
        quantity: model.quantity,
        unit_price: crate::cart::summary::money(model.unit_price),
    }
}

/// Exhaustive compile-time mapping from [`CartItemFilterable`] to ORM columns.
pub const fn cart_item_column(prop: CartItemFilterable) -> entity::Column {
    match prop {
        CartItemFilterable::Cart => entity::Column::CartId,
        CartItemFilterable::Variant => entity::Column::VariantId,
        CartItemFilterable::Quantity => entity::Column::Quantity,
        CartItemFilterable::UnitPrice => entity::Column::UnitPrice,
    }
}

impl OrmResource for CartItem {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: CartItemFilterable) -> entity::Column {
        cart_item_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_cart_item(model)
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
            .inner_join(cart::entity::Entity)
            .filter(cart::entity::Column::UserId.eq(caller_id))
    }
}

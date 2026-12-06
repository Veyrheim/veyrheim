//! Owner-scoped ORM mapping for [`Cart`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, CollectionContext, Iri};

use crate::jwt_authenticator::is_admin;

use super::{Cart, CartFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Cart`] API resource.
pub fn to_cart(model: entity::Model) -> Cart {
    Cart {
        id: model.id,
        user: Iri::from_id(model.user_id),
        currency: model.currency,
        promo_code: model.promo_code,
        status: model.status,
        updated_at: model.updated_at,
    }
}

/// Exhaustive compile-time mapping from [`CartFilterable`] to ORM columns.
pub const fn cart_column(prop: CartFilterable) -> entity::Column {
    match prop {
        CartFilterable::User => entity::Column::UserId,
        CartFilterable::Currency => entity::Column::Currency,
        CartFilterable::PromoCode => entity::Column::PromoCode,
        CartFilterable::Status => entity::Column::Status,
        CartFilterable::UpdatedAt => entity::Column::UpdatedAt,
    }
}

impl OrmResource for Cart {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: CartFilterable) -> entity::Column {
        cart_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_cart(model)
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

impl OrmMutableResource for Cart {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            user_id: Set(self.user.into_id()),
            currency: Set("EUR".to_owned()),
            promo_code: Set(self.promo_code.map(|c| c.trim().to_ascii_uppercase())),
            status: Set("open".to_owned()),
            updated_at: Set(Utc::now()),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            promo_code: Set(self.promo_code.map(|c| c.trim().to_ascii_uppercase())),
            updated_at: Set(Utc::now()),
            ..Default::default()
        })
    }
}

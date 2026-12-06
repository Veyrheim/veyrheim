//! Owner-scoped ORM mapping for [`Address`].

use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Select};
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, CollectionContext, Iri};

use crate::jwt_authenticator::is_admin;

use super::{Address, AddressFilterable, entity};

/// Maps an ORM [`entity::Model`] into an [`Address`] API resource.
pub fn to_address(model: entity::Model) -> Address {
    Address {
        id: model.id,
        user: Iri::from_id(model.user_id),
        label: model.label,
        recipient_name: model.recipient_name,
        line1: model.line1,
        line2: model.line2,
        city: model.city,
        postal_code: model.postal_code,
        country_code: model.country_code,
        phone: model.phone,
        is_default: model.is_default,
    }
}

/// Exhaustive compile-time mapping from [`AddressFilterable`] to ORM columns.
pub const fn address_column(prop: AddressFilterable) -> entity::Column {
    match prop {
        AddressFilterable::User => entity::Column::UserId,
        AddressFilterable::Label => entity::Column::Label,
        AddressFilterable::RecipientName => entity::Column::RecipientName,
        AddressFilterable::Line2 => entity::Column::Line2,
        AddressFilterable::City => entity::Column::City,
        AddressFilterable::PostalCode => entity::Column::PostalCode,
        AddressFilterable::CountryCode => entity::Column::CountryCode,
        AddressFilterable::Phone => entity::Column::Phone,
        AddressFilterable::IsDefault => entity::Column::IsDefault,
    }
}

impl OrmResource for Address {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: AddressFilterable) -> entity::Column {
        address_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_address(model)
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

impl OrmMutableResource for Address {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            user_id: Set(self.user.into_id()),
            label: Set(self.label),
            recipient_name: Set(self.recipient_name),
            line1: Set(self.line1),
            line2: Set(self.line2),
            city: Set(self.city),
            postal_code: Set(self.postal_code),
            country_code: Set(self.country_code.to_ascii_uppercase()),
            phone: Set(self.phone),
            is_default: Set(self.is_default),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            user_id: Set(self.user.into_id()),
            label: Set(self.label),
            recipient_name: Set(self.recipient_name),
            line1: Set(self.line1),
            line2: Set(self.line2),
            city: Set(self.city),
            postal_code: Set(self.postal_code),
            country_code: Set(self.country_code.to_ascii_uppercase()),
            phone: Set(self.phone),
            is_default: Set(self.is_default),
        })
    }
}

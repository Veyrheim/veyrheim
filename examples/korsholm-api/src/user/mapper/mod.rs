//! Explicit mapping between ORM `users` models and the public [`User`] API resource.

use veyrheim::orm::OrmResource;

use super::{User, UserFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`User`] API resource, stripping `password_hash`.
pub fn to_user(model: entity::Model) -> User {
    User {
        id: model.id,
        email: model.email,
        full_name: model.full_name,
        role: model.role,
        is_active: model.is_active,
        created_at: model.created_at,
    }
}

/// Exhaustive compile-time mapping from [`UserFilterable`] to ORM columns.
pub const fn user_column(prop: UserFilterable) -> entity::Column {
    match prop {
        UserFilterable::Email => entity::Column::Email,
        UserFilterable::FullName => entity::Column::FullName,
        UserFilterable::Role => entity::Column::Role,
        UserFilterable::IsActive => entity::Column::IsActive,
        UserFilterable::CreatedAt => entity::Column::CreatedAt,
    }
}

impl OrmResource for User {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: UserFilterable) -> entity::Column {
        user_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_user(model)
    }
}

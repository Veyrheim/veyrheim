//! Explicit mapping between ORM models/columns and [`Collection`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::ApiError;
use veyrheim::orm::{OrmMutableResource, OrmResource};

use super::{Collection, CollectionFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Collection`] API resource.
pub fn to_collection(model: entity::Model) -> Collection {
    Collection {
        id: model.id,
        name: model.name,
        slug: model.slug,
        season: model.season,
        description: model.description,
        is_active: model.is_active,
        launched_at: model.launched_at,
    }
}

/// Exhaustive compile-time mapping from [`CollectionFilterable`] to ORM columns.
pub const fn collection_column(prop: CollectionFilterable) -> entity::Column {
    match prop {
        CollectionFilterable::Name => entity::Column::Name,
        CollectionFilterable::Slug => entity::Column::Slug,
        CollectionFilterable::Season => entity::Column::Season,
        CollectionFilterable::Description => entity::Column::Description,
        CollectionFilterable::IsActive => entity::Column::IsActive,
        CollectionFilterable::LaunchedAt => entity::Column::LaunchedAt,
    }
}

impl OrmResource for Collection {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: CollectionFilterable) -> entity::Column {
        collection_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_collection(model)
    }
}

impl OrmMutableResource for Collection {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(self.name),
            slug: Set(self.slug),
            season: Set(self.season),
            description: Set(self.description),
            is_active: Set(self.is_active),
            launched_at: Set(Utc::now()),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            name: Set(self.name),
            slug: Set(self.slug),
            season: Set(self.season),
            description: Set(self.description),
            is_active: Set(self.is_active),
            launched_at: Set(self.launched_at),
        })
    }
}

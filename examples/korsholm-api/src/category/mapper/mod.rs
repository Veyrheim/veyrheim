//! Explicit mapping between ORM models/columns and [`Category`].

use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, Iri};

use super::{Category, CategoryFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Category`] API resource.
pub fn to_category(model: entity::Model) -> Category {
    Category {
        id: model.id,
        name: model.name,
        slug: model.slug,
        description: model.description,
        sort_order: model.sort_order,
        parent: model.parent_id.map(Iri::from_id),
    }
}

/// Exhaustive compile-time mapping from [`CategoryFilterable`] to ORM columns.
pub const fn category_column(prop: CategoryFilterable) -> entity::Column {
    match prop {
        CategoryFilterable::Name => entity::Column::Name,
        CategoryFilterable::Slug => entity::Column::Slug,
        CategoryFilterable::Description => entity::Column::Description,
        CategoryFilterable::SortOrder => entity::Column::SortOrder,
        CategoryFilterable::Parent => entity::Column::ParentId,
    }
}

impl OrmResource for Category {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: CategoryFilterable) -> entity::Column {
        category_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_category(model)
    }
}

impl OrmMutableResource for Category {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(self.name),
            slug: Set(self.slug),
            description: Set(self.description),
            sort_order: Set(self.sort_order),
            parent_id: Set(self.parent.map(Iri::into_id)),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            name: Set(self.name),
            slug: Set(self.slug),
            description: Set(self.description),
            sort_order: Set(self.sort_order),
            parent_id: Set(self.parent.map(Iri::into_id)),
        })
    }
}

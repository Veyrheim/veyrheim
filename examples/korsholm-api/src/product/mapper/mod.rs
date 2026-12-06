//! Explicit mapping between ORM models/columns and [`Product`] (including `category.name` join).

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::SimpleExpr;
use sea_orm::{EntityTrait, IntoSimpleExpr, Select};
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, CollectionContext, Iri};

use crate::category;

use super::{Product, ProductFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Product`] API resource.
pub fn to_product(model: entity::Model) -> Product {
    Product {
        id: model.id,
        name: model.name,
        slug: model.slug,
        description: model.description,
        composition: model.composition,
        care_instructions: model.care_instructions,
        base_price: crate::cart::summary::money(model.base_price),
        currency: model.currency,
        fit: model.fit,
        gender: model.gender,
        is_featured: model.is_featured,
        is_active: model.is_active,
        category: Iri::from_id(model.category_id),
        collection: model.collection_id.map(Iri::from_id),
        created_at: model.created_at,
    }
}

/// Exhaustive compile-time mapping from [`ProductFilterable`] to ORM columns / joined expressions.
pub fn product_column(prop: ProductFilterable) -> SimpleExpr {
    match prop {
        ProductFilterable::Name => entity::Column::Name.into_simple_expr(),
        ProductFilterable::Slug => entity::Column::Slug.into_simple_expr(),
        ProductFilterable::Description => entity::Column::Description.into_simple_expr(),
        ProductFilterable::Composition => entity::Column::Composition.into_simple_expr(),
        ProductFilterable::CareInstructions => entity::Column::CareInstructions.into_simple_expr(),
        ProductFilterable::BasePrice => entity::Column::BasePrice.into_simple_expr(),
        ProductFilterable::Currency => entity::Column::Currency.into_simple_expr(),
        ProductFilterable::Fit => entity::Column::Fit.into_simple_expr(),
        ProductFilterable::Gender => entity::Column::Gender.into_simple_expr(),
        ProductFilterable::IsFeatured => entity::Column::IsFeatured.into_simple_expr(),
        ProductFilterable::IsActive => entity::Column::IsActive.into_simple_expr(),
        ProductFilterable::Category => entity::Column::CategoryId.into_simple_expr(),
        ProductFilterable::Collection => entity::Column::CollectionId.into_simple_expr(),
        ProductFilterable::CreatedAt => entity::Column::CreatedAt.into_simple_expr(),
        ProductFilterable::CategoryName => category::entity::Column::Name.into_simple_expr(),
    }
}

impl OrmResource for Product {
    type Entity = entity::Entity;
    type FilterColumn = SimpleExpr;

    fn column(prop: ProductFilterable) -> SimpleExpr {
        product_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_product(model)
    }

    fn base_query(_ctx: &CollectionContext<Self>) -> Select<Self::Entity> {
        entity::Entity::find().left_join(category::entity::Entity)
    }
}

impl OrmMutableResource for Product {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(self.name),
            slug: Set(self.slug),
            description: Set(self.description),
            composition: Set(self.composition),
            care_instructions: Set(self.care_instructions),
            base_price: Set(self.base_price),
            currency: Set(self.currency.to_ascii_uppercase()),
            fit: Set(self.fit),
            gender: Set(self.gender),
            is_featured: Set(self.is_featured),
            is_active: Set(self.is_active),
            category_id: Set(self.category.into_id()),
            collection_id: Set(self.collection.map(Iri::into_id)),
            created_at: Set(Utc::now()),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            name: Set(self.name),
            slug: Set(self.slug),
            description: Set(self.description),
            composition: Set(self.composition),
            care_instructions: Set(self.care_instructions),
            base_price: Set(self.base_price),
            currency: Set(self.currency.to_ascii_uppercase()),
            fit: Set(self.fit),
            gender: Set(self.gender),
            is_featured: Set(self.is_featured),
            is_active: Set(self.is_active),
            category_id: Set(self.category.into_id()),
            collection_id: Set(self.collection.map(Iri::into_id)),
            created_at: Set(self.created_at),
        })
    }
}

//! Explicit mapping between ORM models/columns and [`ProductVariant`].

use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, Iri};

use super::{ProductVariant, ProductVariantFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`ProductVariant`] API resource.
pub fn to_product_variant(model: entity::Model) -> ProductVariant {
    ProductVariant {
        id: model.id,
        product: Iri::from_id(model.product_id),
        sku: model.sku,
        size: model.size,
        color: model.color,
        color_hex: model.color_hex,
        price: crate::cart::summary::money(model.price),
        compare_at_price: model.compare_at_price.map(crate::cart::summary::money),
        stock_quantity: model.stock_quantity,
        is_active: model.is_active,
    }
}

/// Exhaustive compile-time mapping from [`ProductVariantFilterable`] to ORM columns.
pub const fn product_variant_column(prop: ProductVariantFilterable) -> entity::Column {
    match prop {
        ProductVariantFilterable::Product => entity::Column::ProductId,
        ProductVariantFilterable::Sku => entity::Column::Sku,
        ProductVariantFilterable::Size => entity::Column::Size,
        ProductVariantFilterable::Color => entity::Column::Color,
        ProductVariantFilterable::Price => entity::Column::Price,
        ProductVariantFilterable::CompareAtPrice => entity::Column::CompareAtPrice,
        ProductVariantFilterable::StockQuantity => entity::Column::StockQuantity,
        ProductVariantFilterable::IsActive => entity::Column::IsActive,
    }
}

impl OrmResource for ProductVariant {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: ProductVariantFilterable) -> entity::Column {
        product_variant_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_product_variant(model)
    }
}

impl OrmMutableResource for ProductVariant {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            product_id: Set(self.product.into_id()),
            sku: Set(self.sku),
            size: Set(self.size),
            color: Set(self.color),
            color_hex: Set(self.color_hex),
            price: Set(self.price),
            compare_at_price: Set(self.compare_at_price),
            stock_quantity: Set(self.stock_quantity),
            is_active: Set(self.is_active),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            product_id: Set(self.product.into_id()),
            sku: Set(self.sku),
            size: Set(self.size),
            color: Set(self.color),
            color_hex: Set(self.color_hex),
            price: Set(self.price),
            compare_at_price: Set(self.compare_at_price),
            stock_quantity: Set(self.stock_quantity),
            is_active: Set(self.is_active),
        })
    }
}

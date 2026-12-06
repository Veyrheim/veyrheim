//! Subresource provider and atomic stock adjustment processor for [`ProductVariant`].

use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::Deserialize;
use veyrheim::orm::{OrmQueryExt, OrmResultExt, paginate};
use veyrheim::{
    ApiDto, ApiError, CollectionContext, CollectionProvider, ConstraintViolation, Page,
    ProcessContext, Processor, processor, provider,
};

use crate::product;

use super::mapper::{product_variant_column, to_product_variant};
use super::{ProductVariant, ProductVariantProductVariantsUriVariables, entity};

/// Payload for `POST /api/variants/{id}/adjust-stock`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct AdjustStockInput {
    /// Signed quantity delta to apply (`+10` to restock, `-2` for inventory write-off).
    #[api(example = "10")]
    #[garde(range(min = -100_000, max = 100_000))]
    pub delta: i32,

    /// Optional audit note describing the stock movement.
    #[api(example = "Copenhagen atelier replenishment batch #14")]
    pub reason: Option<String>,
}

/// Lists all size/color variants for a specific garment (`GET /api/products/{product_id}/variants`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<ProductVariant, ProductVariantProductVariantsUriVariables>
    for ProductVariantsProvider
{
    async fn provide(
        &self,
        ctx: &CollectionContext<ProductVariant, ProductVariantProductVariantsUriVariables>,
    ) -> Result<Page<ProductVariant>, ApiError> {
        let product_id = ctx.uri_variables().product_id;
        if product::entity::Entity::find_by_id(product_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .is_none()
        {
            return Err(ApiError::not_found(format!(
                "Product `{product_id}` was not found."
            )));
        }

        let query = entity::Entity::find()
            .filter(entity::Column::ProductId.eq(product_id))
            .apply_filters(ctx.filters(), product_variant_column)
            .apply_order(ctx.order(), product_variant_column);
        paginate(query, ctx.pagination(), &self.db, to_product_variant).await
    }
}

/// Applies an atomic stock delta to an existing [`ProductVariant`].
#[processor(db: DatabaseConnection)]
impl Processor<ProductVariant, AdjustStockInput, ProductVariant> for AdjustStockProcessor {
    async fn process(
        &self,
        input: AdjustStockInput,
        ctx: &ProcessContext<ProductVariant>,
    ) -> Result<Option<ProductVariant>, ApiError> {
        let prev = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("Product variant was not found."))?;
        let new_stock = prev
            .stock_quantity
            .checked_add(input.delta)
            .filter(|&qty| qty >= 0)
            .ok_or_else(|| {
                ApiError::validation(vec![ConstraintViolation::new(
                    "delta",
                    format!(
                        "Stock adjustment {} would result in negative stock (current stock: {}).",
                        input.delta, prev.stock_quantity
                    ),
                )])
            })?;

        let updated = entity::ActiveModel {
            id: Set(prev.id),
            stock_quantity: Set(new_stock),
            ..Default::default()
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        if let Some(reason) = input.reason {
            tracing::info!(
                variant_id = %prev.id,
                sku = %prev.sku,
                delta = input.delta,
                new_stock,
                reason = %reason,
                "variant stock adjusted"
            );
        }

        Ok(Some(to_product_variant(updated)))
    }
}

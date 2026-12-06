//! Subresource collection providers for [`Product`] under categories and collections.

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use veyrheim::orm::{OrmQueryExt, OrmResultExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page, provider};

use crate::{category, collection};

use super::mapper::{product_column, to_product};
use super::{
    Product, ProductCategoryProductsUriVariables, ProductCollectionProductsUriVariables, entity,
};

/// Lists products belonging to a specific clothing category (`GET /api/categories/{category_id}/products`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Product, ProductCategoryProductsUriVariables> for CategoryProductsProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Product, ProductCategoryProductsUriVariables>,
    ) -> Result<Page<Product>, ApiError> {
        let cat_id = ctx.uri_variables().category_id;
        if category::entity::Entity::find_by_id(cat_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .is_none()
        {
            return Err(ApiError::not_found(format!(
                "Category `{cat_id}` was not found."
            )));
        }

        let query = entity::Entity::find()
            .left_join(category::entity::Entity)
            .filter(entity::Column::CategoryId.eq(cat_id))
            .apply_filters(ctx.filters(), product_column)
            .apply_order(ctx.order(), product_column);
        paginate(query, ctx.pagination(), &self.db, to_product).await
    }
}

/// Lists products belonging to a seasonal collection (`GET /api/collections/{collection_id}/products`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Product, ProductCollectionProductsUriVariables>
    for CollectionProductsProvider
{
    async fn provide(
        &self,
        ctx: &CollectionContext<Product, ProductCollectionProductsUriVariables>,
    ) -> Result<Page<Product>, ApiError> {
        let col_id = ctx.uri_variables().collection_id;
        if collection::entity::Entity::find_by_id(col_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .is_none()
        {
            return Err(ApiError::not_found(format!(
                "Collection `{col_id}` was not found."
            )));
        }

        let query = entity::Entity::find()
            .left_join(category::entity::Entity)
            .filter(entity::Column::CollectionId.eq(col_id))
            .apply_filters(ctx.filters(), product_column)
            .apply_order(ctx.order(), product_column);
        paginate(query, ctx.pagination(), &self.db, to_product).await
    }
}

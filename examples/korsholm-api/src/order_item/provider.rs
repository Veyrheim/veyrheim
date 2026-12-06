//! Subresource provider listing purchased line items for a specific [`crate::order::Order`].

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use veyrheim::orm::{OrmQueryExt, OrmResultExt, paginate};
use veyrheim::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page, provider,
};

use crate::jwt_authenticator::{is_admin, require_user_id};
use crate::order;

use super::mapper::{order_item_column, to_order_item};
use super::{OrderItem, OrderItemOrderItemsUriVariables, entity};

/// Loads a single [`OrderItem`] only if the caller owns its parent order (or holds `ROLE_ADMIN`).
#[provider(db: DatabaseConnection)]
impl ItemProvider<OrderItem> for OrderItemItemProvider {
    async fn provide(&self, ctx: &ItemContext<OrderItem>) -> Result<Option<OrderItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let Some(row) = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?
        else {
            return Ok(None);
        };
        let order_model = order::entity::Entity::find_by_id(row.order_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found("Parent order was not found."))?;
        if !is_admin(ctx.user()) && order_model.user_id != caller_id {
            return Err(ApiError::forbidden(
                "You may only view line items belonging to your own orders.",
            ));
        }
        Ok(Some(to_order_item(row)))
    }
}

/// Lists line items for an order (`GET /api/orders/{order_id}/items`) after verifying ownership.
#[provider(db: DatabaseConnection)]
impl CollectionProvider<OrderItem, OrderItemOrderItemsUriVariables> for OrderItemsProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<OrderItem, OrderItemOrderItemsUriVariables>,
    ) -> Result<Page<OrderItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let order_id = ctx.uri_variables().order_id;
        let order_model = order::entity::Entity::find_by_id(order_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found(format!("Order `{order_id}` was not found.")))?;
        if !is_admin(ctx.user()) && order_model.user_id != caller_id {
            return Err(ApiError::forbidden(
                "You may only inspect line items for your own orders.",
            ));
        }

        let query = entity::Entity::find()
            .filter(entity::Column::OrderId.eq(order_id))
            .apply_filters(ctx.filters(), order_item_column)
            .apply_order(ctx.order(), order_item_column);
        paginate(query, ctx.pagination(), &self.db, to_order_item).await
    }
}

//! Stock-validated, ownership-enforced handlers for [`CartItem`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::Deserialize;
use uuid::Uuid;
use veyrheim::orm::{OrmQueryExt, OrmResultExt, ensure_iri_exists, paginate};
use veyrheim::{
    ApiDto, ApiError, CollectionContext, CollectionProvider, ConstraintViolation, Iri, ItemContext,
    ItemProvider, Page, ProcessContext, Processor, processor, provider,
};

use crate::cart::Cart;
use crate::cart::summary::get_or_create_open_cart;
use crate::jwt_authenticator::{is_admin, require_user_id};
use crate::product_variant::ProductVariant;
use crate::{cart, product_variant};

use super::mapper::{cart_item_column, to_cart_item};
use super::{CartItem, CartItemCartItemsUriVariables, entity};

/// Request payload for `POST /api/cart-items`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct AddCartItemInput {
    /// Optional target [`Cart`] IRI (defaults to the caller's active open cart).
    #[api(example = "/api/carts/019501a0-0000-7000-8000-000000000099")]
    pub cart: Option<Iri<Cart>>,

    /// Garment SKU [`ProductVariant`] IRI to add.
    #[api(example = "/api/variants/019501a0-0000-7000-8000-000000000101")]
    pub variant: Iri<ProductVariant>,

    /// Quantity to add (`1..=50`).
    #[api(example = "1")]
    #[garde(range(min = 1, max = 50))]
    pub quantity: i32,
}

async fn load_owned_cart(
    db: &DatabaseConnection,
    cart_id: Uuid,
    caller_id: Uuid,
    admin: bool,
) -> Result<cart::entity::Model, ApiError> {
    let model = cart::entity::Entity::find_by_id(cart_id)
        .one(db)
        .await
        .into_api_error()?
        .ok_or_else(|| ApiError::not_found(format!("Cart `{cart_id}` was not found.")))?;
    if !admin && model.user_id != caller_id {
        return Err(ApiError::forbidden(
            "You do not have permission to access another customer's cart.",
        ));
    }
    Ok(model)
}

/// Loads a single [`CartItem`] only if the caller owns its parent cart (or holds `ROLE_ADMIN`).
#[provider(db: DatabaseConnection)]
impl ItemProvider<CartItem> for CartItemItemProvider {
    async fn provide(&self, ctx: &ItemContext<CartItem>) -> Result<Option<CartItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let Some(row) = entity::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?
        else {
            return Ok(None);
        };
        let _ = load_owned_cart(&self.db, row.cart_id, caller_id, is_admin(ctx.user())).await?;
        Ok(Some(to_cart_item(row)))
    }
}

/// Lists all line items in a specific cart (`GET /api/carts/{cart_id}/items`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<CartItem, CartItemCartItemsUriVariables> for CartItemsProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<CartItem, CartItemCartItemsUriVariables>,
    ) -> Result<Page<CartItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let cart_id = ctx.uri_variables().cart_id;
        let _ = load_owned_cart(&self.db, cart_id, caller_id, is_admin(ctx.user())).await?;

        let query = entity::Entity::find()
            .filter(entity::Column::CartId.eq(cart_id))
            .apply_filters(ctx.filters(), cart_item_column)
            .apply_order(ctx.order(), cart_item_column);
        paginate(query, ctx.pagination(), &self.db, to_cart_item).await
    }
}

/// Adds a SKU to the caller's open cart (merging quantities if already present) after validating
/// active status and available warehouse stock.
#[processor(db: DatabaseConnection)]
impl Processor<CartItem, AddCartItemInput, CartItem> for AddCartItemProcessor {
    async fn process(
        &self,
        input: AddCartItemInput,
        ctx: &ProcessContext<CartItem>,
    ) -> Result<Option<CartItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let cart_model = match input.cart {
            Some(cart_iri) => {
                load_owned_cart(
                    &self.db,
                    cart_iri.into_id(),
                    caller_id,
                    is_admin(ctx.user()),
                )
                .await?
            }
            None => get_or_create_open_cart(&self.db, caller_id).await?,
        };
        if cart_model.status != "open" {
            return Err(ApiError::conflict(
                "Cannot modify a cart that has already been checked out.",
            ));
        }

        let variant = ensure_iri_exists::<product_variant::entity::Entity, ProductVariant, _>(
            &input.variant,
            &self.db,
            "variant",
        )
        .await?;
        if !variant.is_active {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "variant",
                format!("SKU `{}` is no longer available for purchase.", variant.sku),
            )]));
        }

        let existing = entity::Entity::find()
            .filter(entity::Column::CartId.eq(cart_model.id))
            .filter(entity::Column::VariantId.eq(variant.id))
            .one(&self.db)
            .await
            .into_api_error()?;

        let target_qty = existing
            .as_ref()
            .map_or(input.quantity, |e| e.quantity + input.quantity);
        if target_qty > variant.stock_quantity {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "quantity",
                format!(
                    "Insufficient stock for SKU `{}` (requested {}, available {}).",
                    variant.sku, target_qty, variant.stock_quantity
                ),
            )]));
        }

        let saved = if let Some(prev) = existing {
            entity::ActiveModel {
                id: Set(prev.id),
                quantity: Set(target_qty),
                unit_price: Set(variant.price),
                ..Default::default()
            }
            .update(&self.db)
            .await
            .into_api_error()?
        } else {
            entity::ActiveModel {
                id: Set(Uuid::now_v7()),
                cart_id: Set(cart_model.id),
                variant_id: Set(variant.id),
                quantity: Set(target_qty),
                unit_price: Set(variant.price),
            }
            .insert(&self.db)
            .await
            .into_api_error()?
        };

        let _ = cart::entity::ActiveModel {
            id: Set(cart_model.id),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .update(&self.db)
        .await;

        Ok(Some(to_cart_item(saved)))
    }
}

/// Updates a cart line item quantity after verifying cart ownership and warehouse stock.
#[processor(db: DatabaseConnection)]
impl Processor<CartItem> for UpdateCartItemProcessor {
    async fn process(
        &self,
        item: CartItem,
        ctx: &ProcessContext<CartItem>,
    ) -> Result<Option<CartItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let prev = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("Cart item was not found."))?;
        let cart_model =
            load_owned_cart(&self.db, *prev.cart.id(), caller_id, is_admin(ctx.user())).await?;
        if cart_model.status != "open" {
            return Err(ApiError::conflict(
                "Cannot modify a cart that has already been checked out.",
            ));
        }

        let variant = product_variant::entity::Entity::find_by_id(*prev.variant.id())
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found("Referenced SKU variant was not found."))?;
        if item.quantity > variant.stock_quantity {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "quantity",
                format!(
                    "Insufficient stock for SKU `{}` (requested {}, available {}).",
                    variant.sku, item.quantity, variant.stock_quantity
                ),
            )]));
        }

        let saved = entity::ActiveModel {
            id: Set(prev.id),
            quantity: Set(item.quantity),
            unit_price: Set(variant.price),
            ..Default::default()
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_cart_item(saved)))
    }
}

/// Removes a cart line item after verifying cart ownership.
#[processor(db: DatabaseConnection)]
impl Processor<CartItem> for DeleteCartItemProcessor {
    async fn process(
        &self,
        item: CartItem,
        ctx: &ProcessContext<CartItem>,
    ) -> Result<Option<CartItem>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let _ = load_owned_cart(&self.db, *item.cart.id(), caller_id, is_admin(ctx.user())).await?;
        entity::Entity::delete_by_id(item.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

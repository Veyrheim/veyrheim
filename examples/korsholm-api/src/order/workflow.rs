//! Transactional cart checkout, order cancellation with inventory restoration, and fulfillment
//! status state-machine processors for [`Order`].

use chrono::Utc;
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, ExprTrait, QueryFilter,
    TransactionTrait,
};
use serde::Deserialize;
use uuid::Uuid;
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiDto, ApiError, ConstraintViolation, Iri, ProcessContext, Processor, processor};

use crate::address::Address;
use crate::cart::summary::calculate_pricing;
use crate::jwt_authenticator::{is_admin, require_user_id};
use crate::promo_code::validate::lookup_and_evaluate_promo;
use crate::{address, cart, cart_item, order_item, product, product_variant, promo_code};

use super::mapper::to_order;
use super::{Order, entity};

/// Request payload for `POST /api/carts/{id}/checkout`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct CheckoutInput {
    /// Saved shipping [`Address`] IRI owned by the customer.
    #[api(example = "/api/addresses/019501a0-0000-7000-8000-000000000050")]
    pub shipping_address: Iri<Address>,

    /// Optional promotional code overriding any code staged on the cart.
    #[api(example = "WELCOME15")]
    pub promo_code: Option<String>,
}

/// Request payload for `POST /api/orders/{id}/cancel`.
#[derive(Debug, Clone, Default, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct CancelOrderInput {
    /// Optional customer or staff reason for cancelling the order.
    #[api(example = "Ordered the wrong size; reordering in L.")]
    pub reason: Option<String>,
}

/// Request payload for `POST /api/orders/{id}/status`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct UpdateOrderStatusInput {
    /// Next fulfillment status (`paid`, `packed`, `shipped`, or `delivered`).
    #[api(example = "shipped")]
    #[garde(length(min = 3, max = 32))]
    pub status: String,

    /// Optional carrier tracking number recorded on shipment.
    #[api(example = "DHL-DK-99482716")]
    pub tracking_number: Option<String>,
}

/// Pure fulfillment state-machine transition check.
pub fn is_valid_transition(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        ("pending", "paid") | ("paid", "packed") | ("packed", "shipped") | ("shipped", "delivered")
    )
}

struct ReservedLine {
    variant: product_variant::entity::Model,
    product_name: String,
    quantity: i32,
    line_total: Decimal,
}

async fn load_and_validate_cart(
    txn: &sea_orm::DatabaseTransaction,
    cart_id: Uuid,
    caller_id: Uuid,
    admin: bool,
    addr_id: Uuid,
) -> Result<
    (
        cart::entity::Model,
        address::entity::Model,
        Vec<cart_item::entity::Model>,
    ),
    ApiError,
> {
    let cart_model = cart::entity::Entity::find_by_id(cart_id)
        .one(txn)
        .await
        .into_api_error()?
        .ok_or_else(|| ApiError::not_found(format!("Cart `{cart_id}` was not found.")))?;
    if !admin && cart_model.user_id != caller_id {
        return Err(ApiError::forbidden(
            "You may only check out your own shopping cart.",
        ));
    }
    if cart_model.status != "open" {
        return Err(ApiError::conflict(
            "This shopping cart has already been checked out.",
        ));
    }

    let addr_model = address::entity::Entity::find_by_id(addr_id)
        .one(txn)
        .await
        .into_api_error()?
        .ok_or_else(|| {
            ApiError::validation(vec![ConstraintViolation::new(
                "shipping_address",
                format!("Shipping address `{addr_id}` does not exist."),
            )])
        })?;
    if !admin && addr_model.user_id != cart_model.user_id {
        return Err(ApiError::forbidden(
            "Shipping address does not belong to the cart owner.",
        ));
    }

    let lines = cart_item::entity::Entity::find()
        .filter(cart_item::entity::Column::CartId.eq(cart_id))
        .all(txn)
        .await
        .into_api_error()?;
    if lines.is_empty() {
        return Err(ApiError::validation(vec![ConstraintViolation::new(
            "cart",
            "Cannot check out an empty shopping cart.",
        )]));
    }

    Ok((cart_model, addr_model, lines))
}

async fn reserve_cart_lines(
    txn: &sea_orm::DatabaseTransaction,
    lines: &[cart_item::entity::Model],
) -> Result<(Decimal, Vec<ReservedLine>), ApiError> {
    let mut subtotal = Decimal::ZERO;
    let mut snapshots = Vec::with_capacity(lines.len());
    for line in lines {
        let variant = product_variant::entity::Entity::find_by_id(line.variant_id)
            .one(txn)
            .await
            .into_api_error()?
            .ok_or_else(|| {
                ApiError::validation(vec![ConstraintViolation::new(
                    "variant",
                    format!("Variant `{}` is no longer available.", line.variant_id),
                )])
            })?;
        if !variant.is_active {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "variant",
                format!("SKU `{}` is no longer active.", variant.sku),
            )]));
        }
        if variant.stock_quantity < line.quantity {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "quantity",
                format!(
                    "Insufficient stock for SKU `{}` (requested {}, available {}).",
                    variant.sku, line.quantity, variant.stock_quantity
                ),
            )]));
        }

        let prod = product::entity::Entity::find_by_id(variant.product_id)
            .one(txn)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::internal("Variant references missing product."))?;

        let decremented = product_variant::entity::Entity::update_many()
            .col_expr(
                product_variant::entity::Column::StockQuantity,
                Expr::col(product_variant::entity::Column::StockQuantity).sub(line.quantity),
            )
            .filter(product_variant::entity::Column::Id.eq(variant.id))
            .filter(product_variant::entity::Column::StockQuantity.gte(line.quantity))
            .exec(txn)
            .await
            .into_api_error()?;
        if decremented.rows_affected != 1 {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "quantity",
                format!(
                    "Insufficient stock for SKU `{}` (requested {}).",
                    variant.sku, line.quantity
                ),
            )]));
        }

        let line_total = (variant.price * Decimal::from(line.quantity)).round_dp(2);
        subtotal += line_total;
        snapshots.push(ReservedLine {
            variant,
            product_name: prod.name,
            quantity: line.quantity,
            line_total,
        });
    }
    Ok((subtotal, snapshots))
}

async fn apply_promo_if_present(
    txn: &sea_orm::DatabaseTransaction,
    requested_promo: Option<String>,
    subtotal: Decimal,
) -> Result<(Option<String>, Decimal), ApiError> {
    let Some(code) = requested_promo else {
        return Ok((None, Decimal::ZERO));
    };
    let (promo_opt, eval) = lookup_and_evaluate_promo(txn, &code, subtotal).await?;
    let discount = eval.map_err(|reason| {
        ApiError::validation(vec![ConstraintViolation::new("promo_code", reason)])
    })?;
    if let Some(promo_model) = promo_opt {
        let mut promo_update = promo_code::entity::Entity::update_many()
            .col_expr(
                promo_code::entity::Column::UsedCount,
                Expr::col(promo_code::entity::Column::UsedCount).add(1),
            )
            .filter(promo_code::entity::Column::Id.eq(promo_model.id))
            .filter(promo_code::entity::Column::IsActive.eq(true));
        if let Some(cap) = promo_model.max_uses {
            promo_update = promo_update.filter(promo_code::entity::Column::UsedCount.lt(cap));
        }
        let redeemed = promo_update.exec(txn).await.into_api_error()?;
        if redeemed.rows_affected != 1 {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "promo_code",
                format!(
                    "Promo code `{}` has reached its redemption limit.",
                    promo_model.code
                ),
            )]));
        }
    }
    Ok((Some(code), discount))
}

/// Executes an ACID checkout transaction converting an open [`cart::Cart`] into an [`Order`].
#[processor(db: DatabaseConnection)]
impl Processor<Order, CheckoutInput, Order> for CheckoutCartProcessor {
    async fn process(
        &self,
        input: CheckoutInput,
        ctx: &ProcessContext<Order>,
    ) -> Result<Option<Order>, ApiError> {
        let caller_id = require_user_id(ctx.user())?;
        let admin = is_admin(ctx.user());
        let cart_id = *ctx
            .id()
            .ok_or_else(|| ApiError::bad_request("Missing `{id}` cart path segment."))?;

        let txn = self.db.begin().await.into_api_error()?;
        let (cart_model, addr_model, lines) = load_and_validate_cart(
            &txn,
            cart_id,
            caller_id,
            admin,
            input.shipping_address.into_id(),
        )
        .await?;
        let (subtotal, snapshots) = reserve_cart_lines(&txn, &lines).await?;

        let requested_promo = input
            .promo_code
            .or(cart_model.promo_code.clone())
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());
        let (applied_promo_code, discount_amount) =
            apply_promo_if_present(&txn, requested_promo, subtotal).await?;

        let now = Utc::now();
        let cart_claimed = cart::entity::Entity::update_many()
            .col_expr(cart::entity::Column::Status, Expr::value("checked_out"))
            .col_expr(cart::entity::Column::UpdatedAt, Expr::value(now))
            .filter(cart::entity::Column::Id.eq(cart_id))
            .filter(cart::entity::Column::Status.eq("open"))
            .exec(&txn)
            .await
            .into_api_error()?;
        if cart_claimed.rows_affected != 1 {
            return Err(ApiError::conflict(
                "This shopping cart has already been checked out.",
            ));
        }

        let pricing = calculate_pricing(subtotal, discount_amount);
        let order_id = Uuid::now_v7();
        let random_ref = order_id.simple().to_string()[20..].to_ascii_uppercase();
        let order_number = format!("KH-{}-{random_ref}", now.format("%Y"));

        let saved_order = entity::ActiveModel {
            id: Set(order_id),
            order_number: Set(order_number),
            user_id: Set(cart_model.user_id),
            shipping_address_id: Set(addr_model.id),
            status: Set("pending".to_owned()),
            subtotal: Set(pricing.subtotal),
            discount_amount: Set(pricing.discount_amount),
            shipping_amount: Set(pricing.shipping_amount),
            tax_amount: Set(pricing.tax_amount),
            total_amount: Set(pricing.total_amount),
            currency: Set(cart_model.currency),
            promo_code: Set(applied_promo_code),
            tracking_number: Set(None),
            internal_notes: Set(None),
            created_at: Set(now),
        }
        .insert(&txn)
        .await
        .into_api_error()?;

        for line in snapshots {
            order_item::entity::ActiveModel {
                id: Set(Uuid::now_v7()),
                order_id: Set(order_id),
                variant_id: Set(line.variant.id),
                product_name: Set(line.product_name),
                sku: Set(line.variant.sku),
                size: Set(line.variant.size),
                color: Set(line.variant.color),
                quantity: Set(line.quantity),
                unit_price: Set(line.variant.price),
                line_total: Set(line.line_total),
            }
            .insert(&txn)
            .await
            .into_api_error()?;
        }

        txn.commit().await.into_api_error()?;

        Ok(Some(to_order(saved_order)))
    }
}

/// Cancels a `pending` or `paid` order atomically and restores SKU stock quantities.
#[processor(db: DatabaseConnection)]
impl Processor<Order, CancelOrderInput, Order> for CancelOrderProcessor {
    async fn process(
        &self,
        input: CancelOrderInput,
        ctx: &ProcessContext<Order>,
    ) -> Result<Option<Order>, ApiError> {
        let prev = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("Order was not found."))?;
        if !matches!(prev.status.as_str(), "pending" | "paid") {
            return Err(ApiError::conflict(format!(
                "Order `{}` in status `{}` cannot be cancelled.",
                prev.order_number, prev.status
            )));
        }

        let txn = self.db.begin().await.into_api_error()?;
        let note = match (&prev.internal_notes, input.reason) {
            (Some(existing), Some(reason)) => Some(format!("{existing} | Cancelled: {reason}")),
            (None, Some(reason)) => Some(format!("Cancelled: {reason}")),
            (existing, None) => existing.clone(),
        };

        let cancelled = entity::Entity::update_many()
            .col_expr(entity::Column::Status, Expr::value("cancelled"))
            .col_expr(entity::Column::InternalNotes, Expr::value(note))
            .filter(entity::Column::Id.eq(prev.id))
            .filter(entity::Column::Status.is_in(["pending", "paid"]))
            .exec(&txn)
            .await
            .into_api_error()?;
        if cancelled.rows_affected != 1 {
            return Err(ApiError::conflict(format!(
                "Order `{}` can no longer be cancelled.",
                prev.order_number
            )));
        }

        let items = order_item::entity::Entity::find()
            .filter(order_item::entity::Column::OrderId.eq(prev.id))
            .all(&txn)
            .await
            .into_api_error()?;

        for item in &items {
            product_variant::entity::Entity::update_many()
                .col_expr(
                    product_variant::entity::Column::StockQuantity,
                    Expr::col(product_variant::entity::Column::StockQuantity).add(item.quantity),
                )
                .filter(product_variant::entity::Column::Id.eq(item.variant_id))
                .exec(&txn)
                .await
                .into_api_error()?;
        }

        let updated = entity::Entity::find_by_id(prev.id)
            .one(&txn)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found("Order was not found."))?;

        txn.commit().await.into_api_error()?;
        Ok(Some(to_order(updated)))
    }
}

/// Advances order fulfillment status along the valid state machine (`ROLE_ADMIN`).
#[processor(db: DatabaseConnection)]
impl Processor<Order, UpdateOrderStatusInput, Order> for UpdateOrderStatusProcessor {
    async fn process(
        &self,
        input: UpdateOrderStatusInput,
        ctx: &ProcessContext<Order>,
    ) -> Result<Option<Order>, ApiError> {
        let prev = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("Order was not found."))?;
        let next = input.status.trim().to_ascii_lowercase();
        if !is_valid_transition(&prev.status, &next) {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "status",
                format!(
                    "Invalid order transition from `{}` to `{next}`.",
                    prev.status
                ),
            )]));
        }

        let tracking = input
            .tracking_number
            .or_else(|| prev.tracking_number.clone());
        let transitioned = entity::Entity::update_many()
            .col_expr(entity::Column::Status, Expr::value(next))
            .col_expr(entity::Column::TrackingNumber, Expr::value(tracking))
            .filter(entity::Column::Id.eq(prev.id))
            .filter(entity::Column::Status.eq(&prev.status))
            .exec(&self.db)
            .await
            .into_api_error()?;
        if transitioned.rows_affected != 1 {
            return Err(ApiError::conflict(format!(
                "Order `{}` changed status concurrently and could not be updated.",
                prev.order_number
            )));
        }

        let updated = entity::Entity::find_by_id(prev.id)
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found("Order was not found."))?;

        Ok(Some(to_order(updated)))
    }
}

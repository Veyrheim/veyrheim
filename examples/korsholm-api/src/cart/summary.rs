//! Active shopping bag resolution (`GET /api/cart`) and shared exact-decimal pricing math.

use chrono::Utc;
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
};
use serde::Serialize;
use uuid::Uuid;
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiDto, ApiError, ApiResource, ProcessContext, Processor, processor};

use crate::cart_item;
use crate::jwt_authenticator::require_user_id;
use crate::promo_code::validate::lookup_and_evaluate_promo;

use super::{Cart, entity};

/// Calculated order/cart financial totals rounded to 2 decimal places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricingBreakdown {
    /// Sum of `unit_price * quantity` across all items.
    pub subtotal: Decimal,
    /// Promotional discount applied (`0.00` when none).
    pub discount_amount: Decimal,
    /// Flat 12.00 EUR shipping; free (`0.00`) when post-discount subtotal >= 200.00 EUR or empty.
    pub shipping_amount: Decimal,
    /// 20% European VAT computed on `(subtotal - discount_amount)`.
    pub tax_amount: Decimal,
    /// Final payable grand total.
    pub total_amount: Decimal,
}

/// Rounds `value` to 2 decimal places and rescales so EUR amounts always render with 2 decimals.
pub fn money(value: Decimal) -> Decimal {
    let mut rounded = value.round_dp(2);
    rounded.rescale(2);
    rounded
}

/// Pure exact-decimal pricing calculator shared by cart summaries and transactional checkout.
pub fn calculate_pricing(subtotal: Decimal, discount_amount: Decimal) -> PricingBreakdown {
    let subtotal = money(subtotal);
    let discount_amount = money(discount_amount.min(subtotal).max(Decimal::ZERO));
    let net = (subtotal - discount_amount).max(Decimal::ZERO);
    let free_shipping_threshold = Decimal::from(200);
    let shipping_amount = if net == Decimal::ZERO || net >= free_shipping_threshold {
        money(Decimal::ZERO)
    } else {
        money(Decimal::from(12))
    };
    let tax_amount = money(net * Decimal::new(20, 2));
    let total_amount = money(net + shipping_amount + tax_amount);

    PricingBreakdown {
        subtotal,
        discount_amount,
        shipping_amount,
        tax_amount,
        total_amount,
    }
}

/// Live shopping bag summary returned by `GET /api/cart`.
#[derive(Debug, Clone, Serialize, ApiDto)]
pub struct CartSummaryOutput {
    /// Canonical JSON-LD IRI of the active cart (pass its UUID to `POST /api/carts/{id}/checkout`).
    #[api(example = "/api/carts/019501a0-0000-7000-8000-000000000099")]
    pub cart: String,

    /// Active cart UUID for convenience.
    pub cart_id: Uuid,

    /// Three-letter ISO 4217 currency code.
    #[api(example = "EUR")]
    pub currency: String,

    /// Currently staged promo code, if any.
    #[api(example = "WELCOME15")]
    pub promo_code: Option<String>,

    /// Total number of garment units in the bag.
    #[api(example = "2")]
    pub item_count: i32,

    /// Merchandise subtotal before discounts and VAT.
    #[api(example = "420.00")]
    pub subtotal: Decimal,

    /// Estimated promotional savings.
    #[api(example = "63.00")]
    pub discount_amount: Decimal,

    /// Shipping fee (`0.00` on orders over 200 EUR).
    #[api(example = "0.00")]
    pub shipping_amount: Decimal,

    /// 20% VAT on discounted merchandise.
    #[api(example = "71.40")]
    pub tax_amount: Decimal,

    /// Estimated grand total at checkout.
    #[api(example = "428.40")]
    pub total_amount: Decimal,
}

/// Finds the caller's existing `open` cart or creates a fresh EUR cart automatically.
///
/// # Errors
///
/// Returns [`ApiError`] if database queries fail.
pub async fn get_or_create_open_cart<C: ConnectionTrait>(
    db: &C,
    user_id: Uuid,
) -> Result<entity::Model, ApiError> {
    if let Some(existing) = entity::Entity::find()
        .filter(entity::Column::UserId.eq(user_id))
        .filter(entity::Column::Status.eq("open"))
        .one(db)
        .await
        .into_api_error()?
    {
        return Ok(existing);
    }

    entity::ActiveModel {
        id: Set(Uuid::now_v7()),
        user_id: Set(user_id),
        currency: Set("EUR".to_owned()),
        promo_code: Set(None),
        status: Set("open".to_owned()),
        updated_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .into_api_error()
}

/// Returns or creates the authenticated customer's active shopping bag with calculated totals.
#[processor(db: DatabaseConnection)]
impl Processor<Cart, (), CartSummaryOutput> for CurrentCartProcessor {
    async fn process(
        &self,
        (): (),
        ctx: &ProcessContext<Cart>,
    ) -> Result<Option<CartSummaryOutput>, ApiError> {
        let user_id = require_user_id(ctx.user())?;
        let cart = get_or_create_open_cart(&self.db, user_id).await?;
        let items = cart_item::entity::Entity::find()
            .filter(cart_item::entity::Column::CartId.eq(cart.id))
            .all(&self.db)
            .await
            .into_api_error()?;

        let mut subtotal = Decimal::ZERO;
        let mut item_count = 0_i32;
        for item in &items {
            subtotal += item.unit_price * Decimal::from(item.quantity);
            item_count += item.quantity;
        }

        let discount = if let Some(code) = cart.promo_code.as_deref() {
            let (_, eval) = lookup_and_evaluate_promo(&self.db, code, subtotal).await?;
            eval.unwrap_or(Decimal::ZERO)
        } else {
            Decimal::ZERO
        };

        let pricing = calculate_pricing(subtotal, discount);
        Ok(Some(CartSummaryOutput {
            cart: Cart::iri_from_id(&cart.id),
            cart_id: cart.id,
            currency: cart.currency,
            promo_code: cart.promo_code,
            item_count,
            subtotal: pricing.subtotal,
            discount_amount: pricing.discount_amount,
            shipping_amount: pricing.shipping_amount,
            tax_amount: pricing.tax_amount,
            total_amount: pricing.total_amount,
        }))
    }
}

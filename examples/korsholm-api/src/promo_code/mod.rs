//! `PromoCode` resource slice: promotional discount campaigns and real-time code validation.

pub mod entity;
pub mod mapper;
pub mod validate;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::ApiResource;
use veyrheim::orm::{OrmProcessor, OrmProvider};

use self::validate::{PromoValidationOutput, ValidatePromoInput, ValidatePromoProcessor};

/// A promotional discount code supporting percentage or fixed-amount cart savings.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "PromoCode",
    path = "/api/promo-codes",
    types = ["https://schema.org/Offer"],
    tag = "Promotions",
    provider = OrmProvider<PromoCode>,
    processor = OrmProcessor<PromoCode>,
    pagination(items_per_page = 25, max_items_per_page = 100, client_items_per_page = true),
    order(code = "asc"),
    validate,
    operations(
        get(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to inspect promo code configuration.",
            summary = "Retrieve a promotional code (admin)",
        ),
        get_collection(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to list promo codes.",
            summary = "List all promotional codes (admin)",
        ),
        post(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to create promo codes.",
            summary = "Create a promotional code (admin)",
        ),
        put(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to replace promo codes.",
            summary = "Replace a promotional code (admin)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update promo codes.",
            summary = "Update a promotional code (admin)",
        ),
        delete(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to delete promo codes.",
            summary = "Delete a promotional code (admin)",
        ),
        custom(
            name = "validate_promo_code",
            method = "POST",
            path = "/api/promo-codes/validate",
            processor = ValidatePromoProcessor,
            input = ValidatePromoInput,
            output = PromoValidationOutput,
            summary = "Validate a promotional code against a cart subtotal",
            description = "Checks whether a promo code is active, unexpired, within usage limits, and meets the minimum order threshold, returning the exact discount amount in EUR.",
            status = 200,
        ),
    ),
)]
pub struct PromoCode {
    /// Canonical UUID v7 promo code identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Case-insensitive uppercase promotional code string.
    #[api(read, write, filter(exact), sortable, example = "WELCOME15")]
    #[garde(length(min = 3, max = 40))]
    pub code: String,

    /// Customer-facing summary of the promotion.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        example = "15% off your first order over 100 EUR"
    )]
    #[garde(length(min = 1, max = 240))]
    pub description: String,

    /// Discount calculation strategy (`percentage` or `fixed`).
    #[api(read, write, filter(exact), example = "percentage")]
    #[garde(length(min = 4, max = 20))]
    pub discount_type: String,

    /// Percentage (`1..=90`) or fixed currency discount amount.
    #[api(read, write, filter(range), sortable, example = "15.00")]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(10_000)))]
    pub discount_value: Decimal,

    /// Minimum cart subtotal required before the code applies.
    #[api(read, write, filter(range), sortable, example = "100.00")]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(100_000)))]
    pub min_order_amount: Decimal,

    /// Optional global redemption cap (`null` for unlimited redemptions).
    #[api(read, write, filter(exists), example = "500")]
    pub max_uses: Option<i32>,

    /// Number of completed orders that have redeemed this code.
    #[api(read, filter(numeric), sortable, example = "0")]
    pub used_count: i32,

    /// Whether the campaign is currently enabled.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_active: bool,

    /// Optional UTC expiration timestamp.
    #[api(read, write, filter(exists))]
    pub expires_at: Option<DateTime<Utc>>,
}

//! `Cart` resource slice: authenticated shopping bags, live summary, and pricing helpers.

pub mod entity;
pub mod mapper;
pub mod summary;

use chrono::{DateTime, Utc};
use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::user::User;

use self::summary::{CartSummaryOutput, CurrentCartProcessor};

/// An authenticated customer's shopping bag.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Cart",
    path = "/api/carts",
    types = ["https://schema.org/Cart"],
    tag = "Shopping Cart",
    provider = OrmProvider<Cart>,
    processor = OrmProcessor<Cart>,
    pagination(items_per_page = 20, max_items_per_page = 100, client_items_per_page = true),
    order(updated_at = "desc"),
    validate,
    operations(
        get(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only access your own shopping cart.",
            summary = "Retrieve a shopping cart",
        ),
        get_collection(
            security = "is_authenticated()",
            security_message = "Sign in to view your shopping carts.",
            summary = "List shopping carts for the authenticated customer",
        ),
        patch(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only update your own shopping cart.",
            summary = "Apply or clear a promo code on a shopping cart",
        ),
        delete(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only delete your own shopping cart.",
            summary = "Discard a shopping cart",
        ),
        custom(
            name = "get_active_cart",
            method = "GET",
            path = "/api/cart",
            processor = CurrentCartProcessor,
            output = CartSummaryOutput,
            security = "is_authenticated()",
            security_message = "Sign in to inspect your active shopping bag.",
            summary = "Retrieve or initialize the active shopping bag with calculated totals",
            description = "Returns the authenticated customer's open cart (creating one automatically if none exists), including live item count, subtotal, promotional discount, shipping cost (free over 200 EUR), 20% VAT, and grand total.",
            status = 200,
        ),
    ),
)]
pub struct Cart {
    /// Canonical UUID v7 cart identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Owning customer [`User`] IRI.
    #[api(read, filter(exact))]
    pub user: Iri<User>,

    /// Three-letter ISO 4217 currency code (storefront prices are denominated in `EUR`).
    #[api(read, filter(exact), example = "EUR")]
    pub currency: String,

    /// Optional promotional code staged on the cart prior to checkout.
    #[api(read, write, filter(exists), example = "WELCOME15")]
    pub promo_code: Option<String>,

    /// Lifecycle state (`open` or `checked_out`).
    #[api(read, filter(exact), example = "open")]
    pub status: String,

    /// Timestamp of the last cart update.
    #[api(read, filter(date), sortable)]
    pub updated_at: DateTime<Utc>,
}

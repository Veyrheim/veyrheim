//! `Order` resource slice: placed orders, transactional checkout, cancellation, and fulfillment
//! state-machine transitions.

pub mod entity;
pub mod mapper;
pub mod workflow;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::address::Address;
use crate::user::User;

use self::workflow::{
    CancelOrderInput, CancelOrderProcessor, CheckoutCartProcessor, CheckoutInput,
    UpdateOrderStatusInput, UpdateOrderStatusProcessor,
};

/// A placed Korsholm Atelier customer order with immutable financial totals and staff-only notes.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Order",
    path = "/api/orders",
    types = ["https://schema.org/Order"],
    tag = "Orders",
    provider = OrmProvider<Order>,
    processor = OrmProcessor<Order>,
    pagination(items_per_page = 20, max_items_per_page = 100, client_items_per_page = true),
    order(created_at = "desc"),
    validate,
    operations(
        get(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only view your own orders.",
            summary = "Retrieve a customer order",
        ),
        get_collection(
            security = "is_authenticated()",
            security_message = "Sign in to view your order history.",
            summary = "List orders (customer sees own orders; admin sees all)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to patch order metadata.",
            summary = "Update staff notes or tracking number on an order (admin)",
        ),
        custom(
            name = "checkout_cart",
            method = "POST",
            path = "/api/carts/{id}/checkout",
            processor = CheckoutCartProcessor,
            input = CheckoutInput,
            security = "is_authenticated()",
            security_message = "Sign in to place an order from your shopping cart.",
            tag = "Shopping Cart",
            summary = "Checkout a shopping cart and place an order",
            description = "Executes an atomic checkout transaction: verifies cart ownership and live SKU stock, applies any promotional code, decrements variant inventory, snapshots purchased line items, marks the cart checked out, and returns the created `Order`.",
            status = 201,
        ),
        custom(
            name = "cancel_order",
            method = "POST",
            path = "/api/orders/{id}/cancel",
            provider = OrmProvider<Order>,
            processor = CancelOrderProcessor,
            input = CancelOrderInput,
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "Only the order owner or an administrator may cancel an order.",
            summary = "Cancel a pending or paid order and restore inventory",
            description = "Transitions an order from `pending` or `paid` to `cancelled` inside a database transaction and restores every purchased variant's stock quantity.",
            status = 200,
        ),
        custom(
            name = "update_order_status",
            method = "POST",
            path = "/api/orders/{id}/status",
            provider = OrmProvider<Order>,
            processor = UpdateOrderStatusProcessor,
            input = UpdateOrderStatusInput,
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to advance order fulfillment status.",
            summary = "Advance order fulfillment status (admin)",
            description = "Enforces the fulfillment state machine (`pending -> paid -> packed -> shipped -> delivered`) and optionally records a carrier tracking number.",
            status = 200,
        ),
    ),
)]
pub struct Order {
    /// Canonical UUID v7 order identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Human-readable unique order reference (for example `KH-2026-A1B2C3D4`).
    #[api(
        read,
        filter(exact),
        sortable,
        iri = "https://schema.org/orderNumber",
        example = "KH-2026-A1B2C3D4"
    )]
    pub order_number: String,

    /// Owning customer [`User`] IRI.
    #[api(read, filter(exact), iri = "https://schema.org/customer")]
    pub user: Iri<User>,

    /// Destination shipping [`Address`] IRI.
    #[api(read, filter(exact))]
    pub shipping_address: Iri<Address>,

    /// Fulfillment status (`pending`, `paid`, `packed`, `shipped`, `delivered`, `cancelled`).
    #[api(
        read,
        filter(exact),
        sortable,
        iri = "https://schema.org/orderStatus",
        example = "pending"
    )]
    pub status: String,

    /// Merchandise subtotal before discounts, shipping, and VAT.
    #[api(read, filter(range), sortable, example = "420.00")]
    pub subtotal: Decimal,

    /// Promotional discount applied at checkout.
    #[api(read, filter(range), sortable, example = "63.00")]
    pub discount_amount: Decimal,

    /// Shipping fee charged (`0.00` for orders >= 200 EUR).
    #[api(read, filter(range), example = "0.00")]
    pub shipping_amount: Decimal,

    /// 20% VAT calculated on discounted merchandise.
    #[api(read, filter(range), example = "71.40")]
    pub tax_amount: Decimal,

    /// Final order total payable.
    #[api(read, filter(range), sortable, example = "428.40")]
    pub total_amount: Decimal,

    /// Three-letter ISO 4217 currency code.
    #[api(read, filter(exact), example = "EUR")]
    pub currency: String,

    /// Promotional code redeemed on this order, if any.
    #[api(read, filter(exists), example = "WELCOME15")]
    pub promo_code: Option<String>,

    /// Carrier shipment tracking number once dispatched.
    #[api(read, write, filter(exists), example = "DHL-DK-99482716")]
    pub tracking_number: Option<String>,

    /// Atelier staff-only fulfillment notes (automatically redacted from customer responses).
    #[api(
        read,
        write,
        security = "is_granted('ROLE_ADMIN')",
        example = "VIP garment bag included; inspect horn buttons before sealing."
    )]
    pub internal_notes: Option<String>,

    /// UTC timestamp when the order was placed.
    #[api(read, filter(date), sortable, iri = "https://schema.org/orderDate")]
    pub created_at: DateTime<Utc>,
}

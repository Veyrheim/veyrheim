//! `OrderItem` resource slice: immutable snapshots of purchased garment SKUs.

pub mod entity;
pub mod mapper;
pub mod provider;

use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::orm::OrmProvider;
use veyrheim::{ApiResource, Iri};

use crate::order::Order;
use crate::product_variant::ProductVariant;

use self::provider::{OrderItemItemProvider, OrderItemsProvider};

/// An immutable snapshot of a purchased garment SKU captured at checkout time.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "OrderItem",
    path = "/api/order-items",
    types = ["https://schema.org/OrderItem"],
    tag = "Orders",
    provider = OrmProvider<OrderItem>,
    pagination(items_per_page = 50, max_items_per_page = 100, client_items_per_page = true),
    validate,
    operations(
        get(
            provider = OrderItemItemProvider,
            security = "is_authenticated()",
            security_message = "Sign in to view order line items.",
            summary = "Retrieve an order line item snapshot",
        ),
        get_collection(
            security = "is_authenticated()",
            security_message = "Sign in to list your order line items.",
            summary = "List purchased line items across your orders",
        ),
        subresource(
            name = "order_items",
            path = "/api/orders/{order_id}/items",
            uri_variables(order_id: Uuid),
            provider = OrderItemsProvider,
            security = "is_authenticated()",
            security_message = "Sign in to inspect line items for an order.",
            summary = "List all purchased line items for a specific order",
        ),
    ),
)]
pub struct OrderItem {
    /// Canonical UUID v7 order item identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Owning [`Order`] IRI.
    #[api(read, filter(exact))]
    pub order: Iri<Order>,

    /// Purchased [`ProductVariant`] IRI.
    #[api(read, filter(exact))]
    pub variant: Iri<ProductVariant>,

    /// Garment display name captured at checkout.
    #[api(
        read,
        filter(search = "partial", case_insensitive),
        example = "Skagen Boiled Wool Overcoat"
    )]
    pub product_name: String,

    /// SKU code captured at checkout.
    #[api(read, filter(exact), example = "KH-COAT-OBS-M")]
    pub sku: String,

    /// Clothing size captured at checkout.
    #[api(read, filter(exact), example = "m")]
    pub size: String,

    /// Colorway captured at checkout.
    #[api(read, filter(exact), example = "Obsidian")]
    pub color: String,

    /// Quantity purchased.
    #[api(read, filter(numeric), example = "1")]
    pub quantity: i32,

    /// Unit price locked at checkout.
    #[api(read, filter(range), example = "420.00")]
    pub unit_price: Decimal,

    /// Line total (`unit_price * quantity`).
    #[api(read, filter(range), example = "420.00")]
    pub line_total: Decimal,
}

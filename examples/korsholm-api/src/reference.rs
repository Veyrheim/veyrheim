//! Read-only JSON-LD lookup enum resources exposed under the `Reference` `OpenAPI` tag.

use veyrheim::ApiResource;

/// Canonical fulfillment states for a Korsholm Atelier customer order.
#[derive(ApiResource, Debug, Clone, Copy, PartialEq, Eq)]
#[api(
    short_name = "OrderStatus",
    path = "/api/order-statuses",
    types = ["https://schema.org/OrderStatus"],
    tag = "Reference",
    cache(max_age = 3600, shared_max_age = 86400, public = true, etag = true),
)]
pub enum OrderStatus {
    /// Order submitted and awaiting payment capture.
    Pending,
    /// Payment confirmed; queued for atelier packing.
    Paid,
    /// Garments inspected, steamed, and packed for dispatch.
    Packed,
    /// Handed off to carrier with a tracking number.
    Shipped,
    /// Delivered to the customer's shipping address.
    Delivered,
    /// Cancelled prior to shipment with inventory restored.
    Cancelled,
}

/// Canonical ready-to-wear clothing sizes available across Korsholm Atelier SKUs.
#[derive(ApiResource, Debug, Clone, Copy, PartialEq, Eq)]
#[api(
    short_name = "ClothingSize",
    path = "/api/clothing-sizes",
    types = ["https://schema.org/SizeSpecification"],
    tag = "Reference",
    cache(max_age = 3600, shared_max_age = 86400, public = true, etag = true),
)]
pub enum ClothingSize {
    /// Extra Small (EU 34 / 44).
    Xs,
    /// Small (EU 36 / 46).
    S,
    /// Medium (EU 38 / 48).
    M,
    /// Large (EU 40 / 50).
    L,
    /// Extra Large (EU 42 / 52).
    Xl,
    /// One Size (scarves, knit accessories, bags).
    OneSize,
}

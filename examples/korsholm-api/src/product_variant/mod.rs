//! `ProductVariant` resource slice: size/color SKUs, stock levels, and atomic inventory adjustment.

pub mod entity;
pub mod handlers;
pub mod mapper;

use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::product::Product;

use self::handlers::{AdjustStockInput, AdjustStockProcessor, ProductVariantsProvider};

/// A concrete size and color SKU of a [`Product`] with live stock quantity and pricing.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "ProductVariant",
    path = "/api/variants",
    types = ["https://schema.org/Offer"],
    tag = "Inventory",
    provider = OrmProvider<ProductVariant>,
    processor = OrmProcessor<ProductVariant>,
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(sku = "asc"),
    cache(max_age = 15, shared_max_age = 60, public = true, etag = true),
    validate,
    operations(
        get(summary = "Retrieve a garment SKU variant"),
        get_collection(summary = "List garment SKU variants"),
        post(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to create SKU variants.",
            summary = "Create a garment SKU variant (admin)",
        ),
        put(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to replace SKU variants.",
            summary = "Replace a garment SKU variant (admin)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update SKU variants.",
            summary = "Update a garment SKU variant (admin)",
        ),
        delete(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to delete SKU variants.",
            summary = "Delete a garment SKU variant (admin)",
        ),
        subresource(
            name = "product_variants",
            path = "/api/products/{product_id}/variants",
            uri_variables(product_id: Uuid),
            provider = ProductVariantsProvider,
            summary = "List all size and color variants for a product",
        ),
        custom(
            name = "adjust_variant_stock",
            method = "POST",
            path = "/api/variants/{id}/adjust-stock",
            provider = OrmProvider<ProductVariant>,
            processor = AdjustStockProcessor,
            input = AdjustStockInput,
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to adjust warehouse stock.",
            summary = "Adjust SKU stock quantity atomically (admin)",
            description = "Applies a positive (restock) or negative (shrinkage/correction) delta to `stock_quantity`. Rejects deltas that would drop stock below zero with `422 Unprocessable Entity`.",
            status = 200,
        ),
    ),
)]
pub struct ProductVariant {
    /// Canonical UUID v7 variant identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Owning [`Product`] IRI.
    #[api(read, write, filter(exact))]
    pub product: Iri<Product>,

    /// Unique warehouse Stock Keeping Unit code.
    #[api(
        read,
        write,
        filter(exact),
        sortable,
        iri = "https://schema.org/sku",
        example = "KH-COAT-OBS-M"
    )]
    #[garde(length(min = 3, max = 64))]
    pub sku: String,

    /// Clothing size slug (for example `xs`, `s`, `m`, `l`, `xl`, `one_size`).
    #[api(read, write, filter(exact), sortable, example = "m")]
    #[garde(length(min = 1, max = 24))]
    pub size: String,

    /// Colorway name.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/color",
        example = "Obsidian"
    )]
    #[garde(length(min = 1, max = 64))]
    pub color: String,

    /// Hex color swatch code for storefront pickers.
    #[api(read, write, example = "#1A1B1E")]
    #[garde(length(min = 4, max = 9))]
    pub color_hex: String,

    /// Selling price for this SKU.
    #[api(
        read,
        write,
        filter(range),
        sortable,
        iri = "https://schema.org/price",
        example = "420.00"
    )]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(50_000)))]
    pub price: Decimal,

    /// Optional original price shown struck-through during archive sales.
    #[api(read, write, filter(exists), example = "490.00")]
    pub compare_at_price: Option<Decimal>,

    /// Available units currently in stock.
    #[api(read, write, filter(range), sortable, example = "18")]
    #[garde(range(min = 0, max = 1_000_000))]
    pub stock_quantity: i32,

    /// Whether this SKU can be added to a customer cart.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_active: bool,
}

//! `Product` resource slice: ready-to-wear clothing items with catalog search, caching, and
//! category/collection subresources.

pub mod entity;
pub mod mapper;
pub mod provider;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::category::Category;
use crate::collection::Collection;

use self::provider::{CategoryProductsProvider, CollectionProductsProvider};

/// A garment in the Korsholm Atelier clothing catalog.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Product",
    path = "/api/products",
    types = ["https://schema.org/Product"],
    tag = "Catalog",
    provider = OrmProvider<Product>,
    processor = OrmProcessor<Product>,
    property_filter,
    pagination(
        items_per_page = 24,
        max_items_per_page = 100,
        client_items_per_page = true,
        client_partial = true,
    ),
    order(created_at = "desc", name = "asc"),
    related_filter(path = "category.name", kind = "search", strategy = "partial", case_insensitive),
    cache(
        max_age = 30,
        shared_max_age = 120,
        stale_while_revalidate = 60,
        public = true,
        vary = ["Accept", "Authorization"],
        etag = true,
    ),
    validate,
    operations(
        get(summary = "Retrieve a clothing product"),
        get_collection(summary = "Search and browse clothing products"),
        post(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to create products.",
            summary = "Create a clothing product (admin)",
        ),
        put(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to replace products.",
            summary = "Replace a clothing product (admin)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update products.",
            summary = "Update a clothing product (admin)",
        ),
        delete(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to delete products.",
            summary = "Delete a clothing product (admin)",
        ),
        subresource(
            name = "category_products",
            path = "/api/categories/{category_id}/products",
            uri_variables(category_id: Uuid),
            provider = CategoryProductsProvider,
            summary = "List products in a clothing category",
        ),
        subresource(
            name = "collection_products",
            path = "/api/collections/{collection_id}/products",
            uri_variables(collection_id: Uuid),
            provider = CollectionProductsProvider,
            summary = "List products in a seasonal collection",
        ),
    ),
)]
pub struct Product {
    /// Canonical UUID v7 product identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Product display name.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name",
        example = "Skagen Boiled Wool Overcoat"
    )]
    #[garde(length(min = 1, max = 180))]
    pub name: String,

    /// Unique storefront URL slug.
    #[api(
        read,
        write,
        filter(exact),
        sortable,
        example = "skagen-boiled-wool-overcoat"
    )]
    #[garde(length(min = 1, max = 180))]
    pub slug: String,

    /// Detailed garment description.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        iri = "https://schema.org/description",
        example = "Double-breasted relaxed overcoat tailored from 520gsm Italian boiled wool with horn buttons."
    )]
    #[garde(length(min = 1, max = 4000))]
    pub description: String,

    /// Fabric composition breakdown.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        example = "80% Virgin Wool, 20% Recycled Polyamide"
    )]
    #[garde(length(min = 1, max = 300))]
    pub composition: String,

    /// Garment care instructions.
    #[api(
        read,
        write,
        filter(exists),
        example = "Dry clean only. Steam lightly inside out."
    )]
    pub care_instructions: Option<String>,

    /// Starting retail price in `currency`.
    #[api(read, write, filter(range), sortable, example = "420.00")]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(50_000)))]
    pub base_price: Decimal,

    /// Three-letter ISO 4217 currency code.
    #[api(read, write, filter(exact), example = "EUR")]
    #[garde(length(min = 3, max = 3))]
    pub currency: String,

    /// Garment silhouette / fit (`tailored`, `relaxed`, `oversized`, `regular`).
    #[api(read, write, filter(exact), sortable, example = "relaxed")]
    #[garde(length(min = 1, max = 40))]
    pub fit: String,

    /// Target department (`unisex`, `women`, `men`).
    #[api(read, write, filter(exact), sortable, example = "unisex")]
    #[garde(length(min = 1, max = 24))]
    pub gender: String,

    /// Highlights the garment on homepage editorial grids.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_featured: bool,

    /// Whether the garment is active and available to browse.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_active: bool,

    /// IRI reference to the garment's [`Category`].
    #[api(read, write, filter(exact), iri = "https://schema.org/category")]
    pub category: Iri<Category>,

    /// Optional IRI reference to a seasonal [`Collection`].
    #[api(read, write, filter(exact), filter(exists))]
    pub collection: Option<Iri<Collection>>,

    /// Timestamp when this garment was published.
    #[api(read, filter(date), sortable)]
    pub created_at: DateTime<Utc>,
}

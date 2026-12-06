//! `CartItem` resource slice: line items inside a customer's shopping bag.

pub mod entity;
pub mod handlers;
pub mod mapper;

use rust_decimal::Decimal;
use uuid::Uuid;
use veyrheim::orm::OrmProvider;
use veyrheim::{ApiResource, Iri};

use crate::cart::Cart;
use crate::product_variant::ProductVariant;

use self::handlers::{
    AddCartItemInput, AddCartItemProcessor, CartItemItemProvider, CartItemsProvider,
    DeleteCartItemProcessor, UpdateCartItemProcessor,
};

/// A garment SKU line item inside an active shopping [`Cart`].
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "CartItem",
    path = "/api/cart-items",
    tag = "Shopping Cart",
    provider = OrmProvider<CartItem>,
    pagination(items_per_page = 50, max_items_per_page = 100, client_items_per_page = true),
    validate,
    operations(
        get(
            provider = CartItemItemProvider,
            security = "is_authenticated()",
            security_message = "Sign in to view cart items.",
            summary = "Retrieve a cart line item",
        ),
        get_collection(
            security = "is_authenticated()",
            security_message = "Sign in to list your cart line items.",
            summary = "List cart items belonging to the authenticated customer",
        ),
        post(
            processor = AddCartItemProcessor,
            input = AddCartItemInput,
            security = "is_authenticated()",
            security_message = "Sign in to add garments to your shopping bag.",
            summary = "Add a garment SKU to your shopping bag",
            description = "Adds a product variant to the authenticated customer's open cart (auto-creating a cart if `cart` is omitted). Adding an existing SKU merges quantities and validates live warehouse stock.",
        ),
        patch(
            processor = UpdateCartItemProcessor,
            security = "is_authenticated()",
            security_message = "Sign in to update cart quantities.",
            summary = "Update the quantity of a cart line item",
        ),
        delete(
            processor = DeleteCartItemProcessor,
            security = "is_authenticated()",
            security_message = "Sign in to remove items from your cart.",
            summary = "Remove a line item from your shopping bag",
        ),
        subresource(
            name = "cart_items",
            path = "/api/carts/{cart_id}/items",
            uri_variables(cart_id: Uuid),
            provider = CartItemsProvider,
            security = "is_authenticated()",
            security_message = "Sign in to list items in your shopping bag.",
            summary = "List all line items inside a specific cart",
        ),
    ),
)]
pub struct CartItem {
    /// Canonical UUID v7 cart item identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Owning shopping [`Cart`] IRI.
    #[api(read, filter(exact))]
    pub cart: Iri<Cart>,

    /// Selected garment SKU [`ProductVariant`] IRI.
    #[api(read, filter(exact))]
    pub variant: Iri<ProductVariant>,

    /// Desired unit quantity (`1..=50`).
    #[api(read, write, filter(numeric), sortable, example = "1")]
    #[garde(range(min = 1, max = 50))]
    pub quantity: i32,

    /// Unit price captured from the variant when added.
    #[api(read, filter(range), sortable, example = "420.00")]
    pub unit_price: Decimal,
}

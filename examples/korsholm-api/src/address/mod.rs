//! `Address` resource slice: owner-scoped customer shipping and billing addresses.

pub mod entity;
pub mod mapper;
pub mod processor;

use uuid::Uuid;
use veyrheim::orm::{OrmProcessor, OrmProvider};
use veyrheim::{ApiResource, Iri};

use crate::user::User;

use self::processor::CreateAddressProcessor;

/// A customer shipping or billing address. Customers only see and modify their own addresses.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Address",
    path = "/api/addresses",
    types = ["https://schema.org/PostalAddress"],
    tag = "Customer Account",
    provider = OrmProvider<Address>,
    processor = OrmProcessor<Address>,
    pagination(items_per_page = 20, max_items_per_page = 100, client_items_per_page = true),
    order(is_default = "desc", label = "asc"),
    validate,
    operations(
        get(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only view your own saved addresses.",
            summary = "Retrieve a saved address",
        ),
        get_collection(
            security = "is_authenticated()",
            security_message = "Sign in to view your saved addresses.",
            summary = "List the authenticated customer's saved addresses",
        ),
        post(
            processor = CreateAddressProcessor,
            security = "is_authenticated()",
            security_message = "Sign in to save a shipping address.",
            summary = "Add a shipping address to your account",
        ),
        put(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only modify your own saved addresses.",
            summary = "Replace a saved address",
        ),
        patch(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only modify your own saved addresses.",
            summary = "Update a saved address",
        ),
        delete(
            security = "is_granted('OWNERSHIP_ACCESS')",
            security_message = "You may only delete your own saved addresses.",
            summary = "Delete a saved address",
        ),
    ),
)]
pub struct Address {
    /// Canonical UUID v7 address identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Owning customer [`User`] IRI (automatically assigned to the authenticated caller on creation).
    #[api(read, filter(exact))]
    pub user: Iri<User>,

    /// Short address label (`Home`, `Atelier`, `Office`).
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        example = "Home"
    )]
    #[garde(length(min = 1, max = 60))]
    pub label: String,

    /// Full recipient name printed on shipping labels.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        example = "Claire Lindqvist"
    )]
    #[garde(length(min = 1, max = 140))]
    pub recipient_name: String,

    /// Primary street address line.
    #[api(
        read,
        write,
        iri = "https://schema.org/streetAddress",
        example = "Bredgade 42, 3. th"
    )]
    #[garde(length(min = 1, max = 200))]
    pub line1: String,

    /// Optional apartment, floor, or care-of line.
    #[api(read, write, filter(exists), example = "Apt 3B")]
    pub line2: Option<String>,

    /// City or locality.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/addressLocality",
        example = "Copenhagen"
    )]
    #[garde(length(min = 1, max = 100))]
    pub city: String,

    /// Postal or ZIP code.
    #[api(
        read,
        write,
        filter(exact),
        iri = "https://schema.org/postalCode",
        example = "1260"
    )]
    #[garde(length(min = 2, max = 24))]
    pub postal_code: String,

    /// Two-letter ISO 3166-1 alpha-2 country code.
    #[api(
        read,
        write,
        filter(exact),
        sortable,
        iri = "https://schema.org/addressCountry",
        example = "DK"
    )]
    #[garde(length(min = 2, max = 2))]
    pub country_code: String,

    /// Optional courier contact phone number.
    #[api(read, write, filter(exists), example = "+45 31 12 45 67")]
    pub phone: Option<String>,

    /// Marks this address as the customer's default checkout destination.
    #[api(read, write, filter(boolean), sortable, example = "true")]
    pub is_default: bool,
}

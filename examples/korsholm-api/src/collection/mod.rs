//! `Collection` resource slice: seasonal capsules and lookbooks.

pub mod entity;
pub mod mapper;

use chrono::{DateTime, Utc};
use uuid::Uuid;
use veyrheim::ApiResource;
use veyrheim::orm::{OrmProcessor, OrmProvider};

/// A seasonal apparel collection or capsule drop (for example Autumn/Winter 2026).
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Collection",
    path = "/api/collections",
    types = ["https://schema.org/Collection"],
    tag = "Catalog",
    provider = OrmProvider<Collection>,
    processor = OrmProcessor<Collection>,
    pagination(items_per_page = 20, max_items_per_page = 100, client_items_per_page = true),
    order(launched_at = "desc"),
    cache(max_age = 60, shared_max_age = 300, public = true, etag = true),
    validate,
    operations(
        get(summary = "Retrieve a seasonal collection"),
        get_collection(summary = "List seasonal collections"),
        post(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to create collections.",
            summary = "Create a seasonal collection (admin)",
        ),
        put(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to replace collections.",
            summary = "Replace a seasonal collection (admin)",
        ),
        patch(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update collections.",
            summary = "Update a seasonal collection (admin)",
        ),
        delete(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to delete collections.",
            summary = "Delete a seasonal collection (admin)",
        ),
    ),
)]
pub struct Collection {
    /// Canonical UUID v7 collection identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Collection title.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name",
        example = "Autumn / Winter 2026"
    )]
    #[garde(length(min = 1, max = 140))]
    pub name: String,

    /// URL-friendly unique collection slug.
    #[api(read, write, filter(exact), sortable, example = "aw26-nordic-wool")]
    #[garde(length(min = 1, max = 140))]
    pub slug: String,

    /// Season code (for example `AW26`, `SS26`, `CORE`).
    #[api(read, write, filter(exact), sortable, example = "AW26")]
    #[garde(length(min = 2, max = 32))]
    pub season: String,

    /// Editorial collection note.
    #[api(
        read,
        write,
        filter(exists),
        example = "Architectural winter silhouettes in recycled merino and boiled wool."
    )]
    pub description: Option<String>,

    /// Whether the collection is currently published on the storefront.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_active: bool,

    /// Timestamp when the collection launched.
    #[api(read, filter(date), sortable)]
    pub launched_at: DateTime<Utc>,
}

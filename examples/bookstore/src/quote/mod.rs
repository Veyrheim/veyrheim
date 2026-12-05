//! Non-SQL `FeaturedQuote` resource slice backed by an in-memory provider (zero database
//! dependencies), demonstrating property-level security (`curated_by` visible to `ROLE_ADMIN`
//! only).

pub mod provider;

use veyrheim::ApiResource;

use self::provider::{FeaturedQuoteCollectionProvider, FeaturedQuoteItemProvider};

/// Literary quote curated by bookstore editors, served from an in-memory non-SQL data source.
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "FeaturedQuote",
    path = "/api/quotes",
    types = ["https://schema.org/Quotation"],
    description = "Curated literary quotes served from a non-SQL in-memory provider.",
    operations(
        get(provider = FeaturedQuoteItemProvider),
        get_collection(provider = FeaturedQuoteCollectionProvider),
    ),
)]
pub struct FeaturedQuote {
    /// Short slug identifier (for example `"fear"`).
    #[api(read, identifier)]
    pub id: String,

    /// Quoted literary text.
    #[api(read, iri = "https://schema.org/text")]
    pub text: String,

    /// Attribution (author and book title).
    #[api(read)]
    pub attribution: String,

    /// Internal editor username — visible only to callers holding `ROLE_ADMIN`.
    #[api(read, security = "is_granted('ROLE_ADMIN')")]
    pub curated_by: String,
}

//! Read-only enum API resource (`GET /api/book-statuses` and `GET /api/book-statuses/{id}`).

use veyrheim::ApiResource;

/// Publication lifecycle status of a catalog book, exposed directly as a read-only JSON-LD enum
/// resource with zero custom providers.
#[derive(ApiResource, Clone, Copy, Debug, PartialEq, Eq)]
#[api(
    short_name = "BookStatus",
    path = "/api/book-statuses",
    description = "Available catalog publication statuses."
)]
pub enum BookStatus {
    /// Draft manuscript not yet publicly released.
    Draft,
    /// Currently published and available for purchase.
    Published,
    /// Historical edition currently out of print.
    OutOfPrint,
}

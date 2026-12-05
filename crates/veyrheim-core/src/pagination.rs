//! Pagination input parsing and paginated collection results (`Page<R>`).

use crate::{ApiError, PaginationConfig};

/// Validated pagination parameters passed into [`crate::CollectionContext`].
///
/// # Examples
///
/// ```
/// use veyrheim_core::{PaginationConfig, PaginationInput};
///
/// let input = PaginationInput::from_query(Some(2), None, PaginationConfig::DEFAULT).unwrap();
/// assert_eq!(input.page(), 2);
/// assert_eq!(input.items_per_page(), 30);
/// assert_eq!(input.offset(), 30);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationInput {
    page: u64,
    items_per_page: u64,
}

impl PaginationInput {
    /// Creates a new [`PaginationInput`] directly (intended for programmatic callers and tests).
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if `page == 0` or `items_per_page == 0`.
    pub fn new(page: u64, items_per_page: u64) -> Result<Self, ApiError> {
        if page == 0 {
            return Err(ApiError::bad_request(
                "Query parameter `page` must be greater than or equal to 1.",
            ));
        }
        if items_per_page == 0 {
            return Err(ApiError::bad_request(
                "Query parameter `itemsPerPage` must be greater than or equal to 1.",
            ));
        }
        Ok(Self {
            page,
            items_per_page,
        })
    }

    /// Validates raw `page` and `itemsPerPage` query values against a [`PaginationConfig`].
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when:
    /// - `page` is `0`;
    /// - `itemsPerPage` is supplied while `client_items_per_page` is disabled;
    /// - `itemsPerPage` is `0` or exceeds `config.max_items_per_page`.
    pub fn from_query(
        page: Option<u64>,
        items_per_page: Option<u64>,
        config: PaginationConfig,
    ) -> Result<Self, ApiError> {
        let page = page.unwrap_or(1);
        if page == 0 {
            return Err(ApiError::bad_request(
                "Query parameter `page` must be greater than or equal to 1.",
            ));
        }

        let resolved_items_per_page = match items_per_page {
            Some(requested) => {
                if !config.client_items_per_page {
                    return Err(ApiError::bad_request(
                        "Client override via `itemsPerPage` is disabled for this resource.",
                    ));
                }
                if requested == 0 {
                    return Err(ApiError::bad_request(
                        "Query parameter `itemsPerPage` must be greater than or equal to 1.",
                    ));
                }
                if requested > config.max_items_per_page {
                    return Err(ApiError::bad_request(format!(
                        "Query parameter `itemsPerPage` ({requested}) exceeds maximum allowed ({}).",
                        config.max_items_per_page
                    )));
                }
                requested
            }
            None => config.items_per_page,
        };

        Ok(Self {
            page,
            items_per_page: resolved_items_per_page,
        })
    }

    /// Returns the 1-based page number.
    pub const fn page(&self) -> u64 {
        self.page
    }

    /// Returns the 0-based page index (convenient for SeaORM's `fetch_page`).
    pub const fn zero_based_page(&self) -> u64 {
        self.page.saturating_sub(1)
    }

    /// Returns the maximum number of items per page.
    pub const fn items_per_page(&self) -> u64 {
        self.items_per_page
    }

    /// Returns the zero-based SQL `OFFSET` (`(page - 1) * items_per_page`).
    pub const fn offset(&self) -> u64 {
        self.zero_based_page().saturating_mul(self.items_per_page)
    }
}

/// Pagination metadata carried alongside a [`Page`] of resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageMode {
    /// Standard page-based pagination with a known total item count.
    Numbered {
        /// Current 1-based page number.
        page: u64,
        /// Page size.
        items_per_page: u64,
        /// Total matching items across all pages.
        total_items: u64,
    },
    /// Partial pagination without a `COUNT(*)` query.
    Partial {
        /// Current 1-based page number.
        page: u64,
        /// Page size.
        items_per_page: u64,
        /// Whether at least one subsequent page exists.
        has_next: bool,
    },
    /// Cursor-based pagination.
    Cursor {
        /// Page size.
        items_per_page: u64,
        /// Opaque cursor pointing to the next page, if any.
        next_cursor: Option<String>,
        /// Opaque cursor pointing to the previous page, if any.
        prev_cursor: Option<String>,
        /// Optional total item count.
        total_items: Option<u64>,
    },
}

/// A page of resources returned by a [`crate::CollectionProvider`].
///
/// # Examples
///
/// ```
/// use veyrheim_core::Page;
///
/// let page = Page::numbered(vec!["a", "b"], 1, 2, 5);
/// assert_eq!(page.items.len(), 2);
/// assert_eq!(page.total_items(), Some(5));
/// assert_eq!(page.last_page(), Some(3));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<R> {
    /// Resources included in this page.
    pub items: Vec<R>,
    /// Pagination mode and totals/cursors.
    pub mode: PageMode,
}

impl<R> Page<R> {
    /// Constructs a page with standard numbered pagination metadata.
    pub fn numbered(items: Vec<R>, page: u64, items_per_page: u64, total_items: u64) -> Self {
        Self {
            items,
            mode: PageMode::Numbered {
                page,
                items_per_page,
                total_items,
            },
        }
    }

    /// Constructs a partial page without a total item count.
    pub fn partial(items: Vec<R>, page: u64, items_per_page: u64, has_next: bool) -> Self {
        Self {
            items,
            mode: PageMode::Partial {
                page,
                items_per_page,
                has_next,
            },
        }
    }

    /// Constructs a cursor-paginated page.
    pub fn cursor(
        items: Vec<R>,
        items_per_page: u64,
        next_cursor: Option<String>,
        prev_cursor: Option<String>,
        total_items: Option<u64>,
    ) -> Self {
        Self {
            items,
            mode: PageMode::Cursor {
                items_per_page,
                next_cursor,
                prev_cursor,
                total_items,
            },
        }
    }

    /// Returns the total item count when available (`Numbered` or counted `Cursor` mode).
    pub const fn total_items(&self) -> Option<u64> {
        match &self.mode {
            PageMode::Numbered { total_items, .. } => Some(*total_items),
            PageMode::Partial { .. } => None,
            PageMode::Cursor { total_items, .. } => *total_items,
        }
    }

    /// Returns the 1-based last page number for numbered pagination.
    pub const fn last_page(&self) -> Option<u64> {
        match self.mode {
            PageMode::Numbered {
                items_per_page,
                total_items,
                ..
            } => {
                if items_per_page == 0 || total_items == 0 {
                    Some(1)
                } else {
                    Some(total_items.div_ceil(items_per_page))
                }
            }
            PageMode::Partial { .. } | PageMode::Cursor { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StatusCode;

    #[test]
    fn rejects_zero_page_and_disabled_client_items_per_page() {
        let err = PaginationInput::from_query(Some(0), None, PaginationConfig::DEFAULT)
            .expect_err("page=0 must fail");
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);

        let err = PaginationInput::from_query(Some(1), Some(10), PaginationConfig::DEFAULT)
            .expect_err("client override disabled");
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn enforces_max_items_per_page_when_client_override_enabled() {
        let cfg = PaginationConfig {
            items_per_page: 20,
            max_items_per_page: 50,
            client_items_per_page: true,
        };

        let ok = PaginationInput::from_query(Some(3), Some(25), cfg).expect("valid");
        assert_eq!(ok.page(), 3);
        assert_eq!(ok.zero_based_page(), 2);
        assert_eq!(ok.items_per_page(), 25);
        assert_eq!(ok.offset(), 50);

        let err = PaginationInput::from_query(Some(1), Some(51), cfg)
            .expect_err("exceeds max_items_per_page");
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn last_page_handles_empty_and_partial_pages() {
        assert_eq!(Page::<i32>::numbered(vec![], 1, 10, 0).last_page(), Some(1));
        assert_eq!(
            Page::<i32>::numbered(vec![1], 1, 10, 10).last_page(),
            Some(1)
        );
        assert_eq!(
            Page::<i32>::numbered(vec![1], 1, 10, 11).last_page(),
            Some(2)
        );
    }
}

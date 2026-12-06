//! Pagination input parsing (page-based, partial, and cursor) and paginated results (`Page<R>`).

use crate::core::{ApiError, PaginationConfig, QueryParams, parse_bool_query};

/// Validated pagination parameters passed into [`crate::core::CollectionContext`].
///
/// # Examples
///
/// ```
/// use veyrheim::core::{PaginationConfig, PaginationInput};
///
/// let input = PaginationInput::from_query(Some(2), None, PaginationConfig::DEFAULT).unwrap();
/// assert_eq!(input.page(), 2);
/// assert_eq!(input.items_per_page(), 30);
/// assert_eq!(input.offset(), 30);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginationInput {
    page: u64,
    items_per_page: u64,
    partial: bool,
    cursor: Option<String>,
}

impl PaginationInput {
    /// Creates a new numbered [`PaginationInput`] directly (intended for programmatic callers and
    /// tests).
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
            partial: false,
            cursor: None,
        })
    }

    /// Marks this pagination input as partial (skipping total item count queries).
    #[must_use]
    pub const fn with_partial(mut self, partial: bool) -> Self {
        self.partial = partial;
        self
    }

    /// Attaches an opaque cursor token for cursor-based pagination.
    #[must_use]
    pub fn with_cursor(mut self, cursor: Option<String>) -> Self {
        self.cursor = cursor;
        self
    }

    /// Validates raw `page` and `itemsPerPage` values against a [`PaginationConfig`].
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on invalid `page` or `itemsPerPage`.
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

        let resolved_items_per_page = resolve_items_per_page(items_per_page, config)?;
        Ok(Self {
            page,
            items_per_page: resolved_items_per_page,
            partial: config.partial,
            cursor: None,
        })
    }

    /// Parses and validates all pagination query parameters (`page`, `itemsPerPage`, `partial`,
    /// `cursor`) from [`QueryParams`] against `config`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when any parameter is malformed, disallowed by `config`, or
    /// combines `page` with `cursor`.
    pub fn from_query_params(
        query: &QueryParams,
        config: PaginationConfig,
    ) -> Result<Self, ApiError> {
        let raw_page = query
            .get_one("page")?
            .map(|raw| {
                raw.parse::<u64>().map_err(|_| {
                    ApiError::bad_request(format!(
                        "Invalid integer value `{raw}` for query parameter `page`."
                    ))
                })
            })
            .transpose()?;

        let raw_items_per_page = query
            .get_one("itemsPerPage")?
            .map(|raw| {
                raw.parse::<u64>().map_err(|_| {
                    ApiError::bad_request(format!(
                        "Invalid integer value `{raw}` for query parameter `itemsPerPage`."
                    ))
                })
            })
            .transpose()?;

        let cursor = query.get_one("cursor")?.map(str::to_owned);
        if cursor.is_some() && !config.cursor {
            return Err(ApiError::bad_request(
                "Cursor pagination (`cursor`) is not enabled for this resource.",
            ));
        }
        if cursor.is_some() && raw_page.is_some() {
            return Err(ApiError::bad_request(
                "Query parameters `page` and `cursor` cannot be combined.",
            ));
        }

        let partial = match query.get_one("partial")? {
            Some(raw) => {
                if !config.client_partial {
                    return Err(ApiError::bad_request(
                        "Client override via `partial` is disabled for this resource.",
                    ));
                }
                parse_bool_query(raw, "partial")?
            }
            None => config.partial,
        };

        let mut input = Self::from_query(raw_page, raw_items_per_page, config)?;
        input.partial = partial;
        input.cursor = cursor;
        Ok(input)
    }

    /// Returns the 1-based page number.
    pub const fn page(&self) -> u64 {
        self.page
    }

    /// Returns the 0-based page index (convenient for ORM `fetch_page` pagination).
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

    /// Returns `true` when partial pagination (no `COUNT(*)`) is requested.
    pub const fn is_partial(&self) -> bool {
        self.partial
    }

    /// Returns the opaque cursor token if cursor pagination was supplied.
    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }
}

fn resolve_items_per_page(
    requested: Option<u64>,
    config: PaginationConfig,
) -> Result<u64, ApiError> {
    match requested {
        Some(value) => {
            if !config.client_items_per_page {
                return Err(ApiError::bad_request(
                    "Client override via `itemsPerPage` is disabled for this resource.",
                ));
            }
            if value == 0 {
                return Err(ApiError::bad_request(
                    "Query parameter `itemsPerPage` must be greater than or equal to 1.",
                ));
            }
            if value > config.max_items_per_page {
                return Err(ApiError::bad_request(format!(
                    "Query parameter `itemsPerPage` ({value}) exceeds maximum allowed ({}).",
                    config.max_items_per_page
                )));
            }
            Ok(value)
        }
        None => Ok(config.items_per_page),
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

/// A page of resources returned by a [`crate::core::CollectionProvider`].
///
/// # Examples
///
/// ```
/// use veyrheim::core::Page;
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
    use crate::core::StatusCode;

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
            ..PaginationConfig::DEFAULT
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
    fn parses_partial_and_cursor_pagination_flags() {
        let cfg = PaginationConfig {
            client_partial: true,
            cursor: true,
            ..PaginationConfig::DEFAULT
        };
        let q = QueryParams::parse(Some("cursor=abc123&partial=true"));
        let parsed = PaginationInput::from_query_params(&q, cfg).expect("valid");
        assert_eq!(parsed.cursor(), Some("abc123"));
        assert!(parsed.is_partial());

        let conflict = QueryParams::parse(Some("page=2&cursor=abc123"));
        assert_eq!(
            PaginationInput::from_query_params(&conflict, cfg)
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );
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

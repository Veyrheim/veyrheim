//! Typed query filters, ordering specifications, sparse fieldsets, and query string parsing.

use std::fmt::Debug;
use std::hash::Hash;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::{ApiError, ApiResource, Iri, ResourceId, ResourceMetadata};

/// Percent-decoded HTTP query string key/value pairs preserving original declaration order.
///
/// Handles both plain keys (`title=Dune`) and bracketed API Platform keys (`order[title]=asc`,
/// `price[gte]=10`, `exists[summary]=true`, `properties[]=title`).
///
/// # Examples
///
/// ```
/// use veyrheim_core::QueryParams;
///
/// let q = QueryParams::parse(Some("title=Dune&price%5Bgte%5D=10&order%5Btitle%5D=asc"));
/// assert_eq!(q.get_all("title"), vec!["Dune"]);
/// assert_eq!(q.get_bracketed("price"), vec![("gte", "10")]);
/// assert_eq!(q.get_bracketed("order"), vec![("title", "asc")]);
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct QueryParams {
    pairs: Vec<(String, String)>,
}

impl QueryParams {
    /// Parses a raw HTTP query string (without a leading `?`).
    pub fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw else {
            return Self::default();
        };
        let mut pairs = Vec::new();
        for part in raw.split('&') {
            if part.is_empty() {
                continue;
            }
            let (raw_k, raw_v) = part.split_once('=').unwrap_or((part, ""));
            pairs.push((percent_decode(raw_k), percent_decode(raw_v)));
        }
        Self { pairs }
    }

    /// Returns all raw decoded `(key, value)` pairs in original order.
    pub fn raw_pairs(&self) -> &[(String, String)] {
        &self.pairs
    }

    /// Returns all values matching `key` or `key[]`.
    pub fn get_all(&self, key: &str) -> Vec<&str> {
        let array_key = format!("{key}[]");
        self.pairs
            .iter()
            .filter(|(k, _)| k == key || k == &array_key)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// Returns at most one value for `key`, failing with `400 Bad Request` if repeated.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if `key` appears multiple times.
    pub fn get_one(&self, key: &str) -> Result<Option<&str>, ApiError> {
        let values: Vec<&str> = self
            .pairs
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect();
        match values.as_slice() {
            [] => Ok(None),
            [single] => Ok(Some(*single)),
            _ => Err(ApiError::bad_request(format!(
                "Query parameter `{key}` must not be specified multiple times."
            ))),
        }
    }

    /// Returns `(subkey, value)` pairs for keys matching `prefix[subkey]`.
    pub fn get_bracketed<'a>(&'a self, prefix: &str) -> Vec<(&'a str, &'a str)> {
        let open = format!("{prefix}[");
        self.pairs
            .iter()
            .filter_map(|(k, v)| {
                let rest = k.strip_prefix(&open)?;
                let subkey = rest.strip_suffix(']')?;
                if subkey.is_empty() {
                    return None;
                }
                Some((subkey, v.as_str()))
            })
            .collect()
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Matching strategy for [`SearchFilter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchStrategy {
    /// Exact equality (`col = value` or `col IN (...)`).
    Exact,
    /// Substring match (`%value%`).
    Partial,
    /// Prefix match (`value%`).
    Start,
    /// Suffix match (`%value`).
    End,
    /// Word prefix match (`value%` or `% value%`).
    WordStart,
}

/// Typed search filter value parsed from `?field=val` or `?field[]=a&field[]=b`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFilter {
    /// Matching strategy.
    pub strategy: SearchStrategy,
    /// Whether matching should be case-insensitive.
    pub case_insensitive: bool,
    /// One or more requested search values.
    pub values: Vec<String>,
}

impl SearchFilter {
    /// Parses a [`SearchFilter`] for `key` from `query`.
    pub fn parse(
        query: &QueryParams,
        key: &str,
        strategy: SearchStrategy,
        case_insensitive: bool,
    ) -> Option<Self> {
        let values: Vec<String> = query.get_all(key).into_iter().map(str::to_owned).collect();
        if values.is_empty() {
            None
        } else {
            Some(Self {
                strategy,
                case_insensitive,
                values,
            })
        }
    }
}

/// Typed scalar value used in generic [`FilterCondition`] entries passed to query builders.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterScalar {
    /// Signed 64-bit integer.
    Int(i64),
    /// 64-bit floating-point number.
    Float(f64),
    /// Exact decimal number.
    Decimal(Decimal),
    /// UUID value (e.g. UUID v7 foreign key extracted from `Iri<T>`).
    Uuid(Uuid),
    /// UTF-8 string value.
    String(String),
}

/// Trait for parsing typed filter values from query parameter strings and converting them to
/// [`FilterScalar`].
pub trait FilterValueType: Clone + Debug + Send + Sync + 'static {
    /// Parses a single query parameter value.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if `raw` is not a valid representation of `Self`.
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError>;

    /// Converts this typed value into a [`FilterScalar`] for provider helpers.
    fn to_filter_scalar(&self) -> FilterScalar;
}

macro_rules! impl_int_filter_value {
    ($($ty:ty),* $(,)?) => {
        $(
            impl FilterValueType for $ty {
                fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
                    raw.parse::<Self>().map_err(|_| {
                        ApiError::bad_request(format!(
                            "Invalid integer value `{raw}` for filter parameter `{param_name}`."
                        ))
                    })
                }

                fn to_filter_scalar(&self) -> FilterScalar {
                    FilterScalar::Int(i64::from(*self))
                }
            }
        )*
    };
}

impl_int_filter_value!(i8, i16, i32, i64, u8, u16, u32);

impl FilterValueType for u64 {
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        raw.parse::<Self>().map_err(|_| {
            ApiError::bad_request(format!(
                "Invalid integer value `{raw}` for filter parameter `{param_name}`."
            ))
        })
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        i64::try_from(*self).map_or_else(
            |_| FilterScalar::String(self.to_string()),
            FilterScalar::Int,
        )
    }
}

impl FilterValueType for f32 {
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        let parsed = raw.parse::<Self>().map_err(|_| {
            ApiError::bad_request(format!(
                "Invalid numeric value `{raw}` for filter parameter `{param_name}`."
            ))
        })?;
        if parsed.is_nan() || parsed.is_infinite() {
            return Err(ApiError::bad_request(format!(
                "Non-finite numeric value `{raw}` for filter parameter `{param_name}`."
            )));
        }
        Ok(parsed)
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        FilterScalar::Float(f64::from(*self))
    }
}

impl FilterValueType for f64 {
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        let parsed = raw.parse::<Self>().map_err(|_| {
            ApiError::bad_request(format!(
                "Invalid numeric value `{raw}` for filter parameter `{param_name}`."
            ))
        })?;
        if parsed.is_nan() || parsed.is_infinite() {
            return Err(ApiError::bad_request(format!(
                "Non-finite numeric value `{raw}` for filter parameter `{param_name}`."
            )));
        }
        Ok(parsed)
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        FilterScalar::Float(*self)
    }
}

impl FilterValueType for Decimal {
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        raw.parse::<Self>().map_err(|_| {
            ApiError::bad_request(format!(
                "Invalid decimal value `{raw}` for filter parameter `{param_name}`."
            ))
        })
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        FilterScalar::Decimal(*self)
    }
}

impl FilterValueType for Uuid {
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        Self::parse_str(raw).map_err(|_| {
            ApiError::bad_request(format!(
                "Invalid UUID value `{raw}` for filter parameter `{param_name}`."
            ))
        })
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        FilterScalar::Uuid(*self)
    }
}

impl FilterValueType for String {
    fn parse_filter_value(raw: &str, _param_name: &str) -> Result<Self, ApiError> {
        Ok(raw.to_owned())
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        FilterScalar::String(self.clone())
    }
}

impl<R> FilterValueType for Iri<R>
where
    R: ApiResource,
    R::Id: FilterValueType,
{
    fn parse_filter_value(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        if raw.starts_with('/') {
            Self::parse(raw)
        } else {
            R::Id::parse_id(raw).map(Self::from_id).map_err(|_| {
                ApiError::bad_request(format!(
                    "Invalid IRI or identifier `{raw}` for filter parameter `{param_name}`."
                ))
            })
        }
    }

    fn to_filter_scalar(&self) -> FilterScalar {
        self.id().to_filter_scalar()
    }
}

/// Typed range filter (`[gt]`, `[gte]`, `[lt]`, `[lte]`, `[between]=min..max`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeFilter<T> {
    /// Strictly greater than (`>`).
    pub gt: Option<T>,
    /// Greater than or equal (`>=`).
    pub gte: Option<T>,
    /// Strictly less than (`<`).
    pub lt: Option<T>,
    /// Less than or equal (`<=`).
    pub lte: Option<T>,
    /// Inclusive range (`BETWEEN a AND b`).
    pub between: Option<(T, T)>,
}

impl<T: FilterValueType> RangeFilter<T> {
    /// Parses range bounds for `key` from `query`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on unknown range operators or invalid bound values.
    pub fn parse(query: &QueryParams, key: &str) -> Result<Option<Self>, ApiError> {
        let entries = query.get_bracketed(key);
        if entries.is_empty() {
            return Ok(None);
        }

        let mut gt = None;
        let mut gte = None;
        let mut lt = None;
        let mut lte = None;
        let mut between = None;

        for (op, raw) in entries {
            let param = format!("{key}[{op}]");
            match op {
                "gt" => gt = Some(T::parse_filter_value(raw, &param)?),
                "gte" => gte = Some(T::parse_filter_value(raw, &param)?),
                "lt" => lt = Some(T::parse_filter_value(raw, &param)?),
                "lte" => lte = Some(T::parse_filter_value(raw, &param)?),
                "between" => {
                    let (lo_raw, hi_raw) = raw.split_once("..").ok_or_else(|| {
                        ApiError::bad_request(format!(
                            "Invalid range `{raw}` for `{param}`; expected `min..max`."
                        ))
                    })?;
                    let lo = T::parse_filter_value(lo_raw, &param)?;
                    let hi = T::parse_filter_value(hi_raw, &param)?;
                    between = Some((lo, hi));
                }
                other => {
                    return Err(ApiError::bad_request(format!(
                        "Unknown range operator `{other}` on `{key}`; expected one of: \
                         `gt`, `gte`, `lt`, `lte`, `between`."
                    )));
                }
            }
        }

        Ok(Some(Self {
            gt,
            gte,
            lt,
            lte,
            between,
        }))
    }

    /// Converts all bounds into [`FilterScalar`] for query-builder helpers.
    pub fn to_scalars(&self) -> RangeFilter<FilterScalar> {
        RangeFilter {
            gt: self.gt.as_ref().map(FilterValueType::to_filter_scalar),
            gte: self.gte.as_ref().map(FilterValueType::to_filter_scalar),
            lt: self.lt.as_ref().map(FilterValueType::to_filter_scalar),
            lte: self.lte.as_ref().map(FilterValueType::to_filter_scalar),
            between: self
                .between
                .as_ref()
                .map(|(a, b)| (a.to_filter_scalar(), b.to_filter_scalar())),
        }
    }
}

/// Null-value semantics for [`DateFilter`] (matching API Platform's `DateFilter`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DateNullManagement {
    /// Exclude `NULL` rows when filtering by date.
    #[default]
    ExcludeNull,
    /// Treat `NULL` rows as matching `before` / `strictly_before` comparisons.
    IncludeNullBefore,
    /// Treat `NULL` rows as matching `after` / `strictly_after` comparisons.
    IncludeNullAfter,
}

/// Typed date/time filter (`[before]`, `[strictly_before]`, `[after]`, `[strictly_after]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateFilter {
    /// Inclusive upper bound (`<=`).
    pub before: Option<DateTime<Utc>>,
    /// Exclusive upper bound (`<`).
    pub strictly_before: Option<DateTime<Utc>>,
    /// Inclusive lower bound (`>=`).
    pub after: Option<DateTime<Utc>>,
    /// Exclusive lower bound (`>`).
    pub strictly_after: Option<DateTime<Utc>>,
    /// Null-handling behavior.
    pub null_management: DateNullManagement,
}

impl DateFilter {
    /// Parses date bounds for `key` from `query`.
    ///
    /// Accepts RFC 3339 timestamps (`2026-01-15T12:00:00Z`) and `YYYY-MM-DD` calendar dates
    /// (interpreted as `00:00:00Z`).
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on unknown operators or invalid date syntax.
    pub fn parse(
        query: &QueryParams,
        key: &str,
        null_management: DateNullManagement,
    ) -> Result<Option<Self>, ApiError> {
        let entries = query.get_bracketed(key);
        if entries.is_empty() {
            return Ok(None);
        }

        let mut before = None;
        let mut strictly_before = None;
        let mut after = None;
        let mut strictly_after = None;

        for (op, raw) in entries {
            let param = format!("{key}[{op}]");
            match op {
                "before" => before = Some(parse_datetime(raw, &param)?),
                "strictly_before" => strictly_before = Some(parse_datetime(raw, &param)?),
                "after" => after = Some(parse_datetime(raw, &param)?),
                "strictly_after" => strictly_after = Some(parse_datetime(raw, &param)?),
                other => {
                    return Err(ApiError::bad_request(format!(
                        "Unknown date operator `{other}` on `{key}`; expected one of: \
                         `before`, `strictly_before`, `after`, `strictly_after`."
                    )));
                }
            }
        }

        Ok(Some(Self {
            before,
            strictly_before,
            after,
            strictly_after,
            null_management,
        }))
    }
}

fn parse_datetime(raw: &str, param: &str) -> Result<DateTime<Utc>, ApiError> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        && let Some(naive_dt) = date.and_hms_opt(0, 0, 0)
    {
        return Ok(Utc.from_utc_datetime(&naive_dt));
    }
    Err(ApiError::bad_request(format!(
        "Invalid date/time `{raw}` for filter parameter `{param}`; expected RFC 3339 or YYYY-MM-DD."
    )))
}

/// Parses a strict boolean query value (`true`, `false`, `1`, `0`).
///
/// # Errors
///
/// Returns `400 Bad Request` on any other value.
pub fn parse_bool_query(raw: &str, param_name: &str) -> Result<bool, ApiError> {
    match raw.to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(ApiError::bad_request(format!(
            "Invalid boolean value `{raw}` for `{param_name}`; expected `true`, `false`, `1`, or `0`."
        ))),
    }
}

/// Typed boolean filter parsed from `?field=true|false|1|0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BooleanFilter(pub bool);

impl BooleanFilter {
    /// Parses a [`BooleanFilter`] for `key` from `query`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on invalid boolean syntax or repeated keys.
    pub fn parse(query: &QueryParams, key: &str) -> Result<Option<Self>, ApiError> {
        query
            .get_one(key)?
            .map(|raw| parse_bool_query(raw, key).map(Self))
            .transpose()
    }
}

/// Typed numeric equality filter parsed from `?field=42` or `?field[]=1&field[]=2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumericFilter<T>(pub Vec<T>);

impl<T: FilterValueType> NumericFilter<T> {
    /// Parses a [`NumericFilter`] for `key` from `query`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if any value fails to parse as `T`.
    pub fn parse(query: &QueryParams, key: &str) -> Result<Option<Self>, ApiError> {
        let raw_values = query.get_all(key);
        if raw_values.is_empty() {
            return Ok(None);
        }
        let mut parsed = Vec::with_capacity(raw_values.len());
        for raw in raw_values {
            parsed.push(T::parse_filter_value(raw, key)?);
        }
        Ok(Some(Self(parsed)))
    }

    /// Converts all numeric values into [`FilterScalar`] entries.
    pub fn to_scalars(&self) -> Vec<FilterScalar> {
        self.0
            .iter()
            .map(FilterValueType::to_filter_scalar)
            .collect()
    }
}

/// Typed exact-match filter for scalar or [`Iri`] values (`?author=/authors/{id}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactFilter<T>(pub Vec<T>);

impl<T: FilterValueType> ExactFilter<T> {
    /// Parses an [`ExactFilter`] for `key` from `query`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if any value is malformed or points to a foreign IRI route.
    pub fn parse(query: &QueryParams, key: &str) -> Result<Option<Self>, ApiError> {
        let raw_values = query.get_all(key);
        if raw_values.is_empty() {
            return Ok(None);
        }
        let mut parsed = Vec::with_capacity(raw_values.len());
        for raw in raw_values {
            parsed.push(T::parse_filter_value(raw, key)?);
        }
        Ok(Some(Self(parsed)))
    }

    /// Converts all exact values into [`FilterScalar`] entries.
    pub fn to_scalars(&self) -> Vec<FilterScalar> {
        self.0
            .iter()
            .map(FilterValueType::to_filter_scalar)
            .collect()
    }
}

/// Typed existence (`IS NOT NULL` / `IS NULL`) filter parsed from `?exists[field]=true|false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExistsFilter(pub bool);

impl ExistsFilter {
    /// Parses an [`ExistsFilter`] for `field` from `?exists[field]=...`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if the value is not a valid boolean.
    pub fn parse(query: &QueryParams, field: &str) -> Result<Option<Self>, ApiError> {
        let key = format!("exists[{field}]");
        query
            .get_one(&key)?
            .map(|raw| parse_bool_query(raw, &key).map(Self))
            .transpose()
    }
}

/// Sort direction for [`OrderSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    /// Ascending (`ASC`).
    Asc,
    /// Descending (`DESC`).
    Desc,
}

impl SortDirection {
    /// Parses `"asc"` or `"desc"` (case-insensitive).
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` for any other direction string.
    pub fn parse(raw: &str, param_name: &str) -> Result<Self, ApiError> {
        match raw.to_ascii_lowercase().as_str() {
            "asc" => Ok(Self::Asc),
            "desc" => Ok(Self::Desc),
            _ => Err(ApiError::bad_request(format!(
                "Invalid sort direction `{raw}` for `{param_name}`; expected `asc` or `desc`."
            ))),
        }
    }
}

/// Ordered list of `(property, SortDirection)` pairs exposed on [`crate::CollectionContext`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderSpec<F> {
    entries: Vec<(F, SortDirection)>,
}

impl<F> Default for OrderSpec<F> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<F> OrderSpec<F> {
    /// Creates an [`OrderSpec`] from explicit entries.
    pub const fn new(entries: Vec<(F, SortDirection)>) -> Self {
        Self { entries }
    }

    /// Returns the ordered `(property, direction)` slice.
    pub fn entries(&self) -> &[(F, SortDirection)] {
        &self.entries
    }

    /// Returns `true` if no ordering rules are active.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Parses `?order[field]=asc|desc` entries against a resource's sortable lookup table, falling back
/// to `default_order` when no `order[...]` parameters are supplied.
///
/// # Errors
///
/// Returns `400 Bad Request` if an unknown/non-sortable property or invalid direction is requested.
pub fn parse_order_query<F: Copy>(
    query: &QueryParams,
    default_order: &[(F, SortDirection)],
    lookup: impl Fn(&str) -> Option<F>,
) -> Result<OrderSpec<F>, ApiError> {
    let raw_orders = query.get_bracketed("order");
    if raw_orders.is_empty() {
        return Ok(OrderSpec::new(default_order.to_vec()));
    }

    let mut parsed = Vec::with_capacity(raw_orders.len());
    for (field, dir_raw) in raw_orders {
        let Some(prop) = lookup(field) else {
            return Err(ApiError::bad_request(format!(
                "Property `{field}` is not sortable."
            )));
        };
        let dir = SortDirection::parse(dir_raw, &format!("order[{field}]"))?;
        parsed.push((prop, dir));
    }

    Ok(OrderSpec::new(parsed))
}

/// Parses sparse fieldset parameters (`?properties[]=title&properties[]=price` or
/// `?properties=title,price`) when `metadata.property_filter_enabled` is `true`.
///
/// # Errors
///
/// Returns `400 Bad Request` if any requested property is not a readable property on `metadata`.
pub fn parse_sparse_fields(
    query: &QueryParams,
    metadata: &ResourceMetadata,
) -> Result<Option<Vec<String>>, ApiError> {
    if !metadata.property_filter_enabled {
        return Ok(None);
    }

    let raw_values = query.get_all("properties");
    if raw_values.is_empty() {
        return Ok(None);
    }

    let mut fields = Vec::new();
    for raw in raw_values {
        for part in raw.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let valid = metadata
                .properties
                .iter()
                .any(|p| p.readable && p.serialized_name == trimmed);
            if !valid {
                return Err(ApiError::bad_request(format!(
                    "Unknown or non-readable property `{trimmed}` in `properties` filter."
                )));
            }
            if !fields.iter().any(|existing| existing == trimmed) {
                fields.push(trimmed.to_owned());
            }
        }
    }

    if fields.is_empty() {
        Ok(None)
    } else {
        Ok(Some(fields))
    }
}

/// Active filter condition paired with a [`ResourceFilters::Filterable`] variant for generic
/// provider helpers such as `veyrheim_seaorm::SeaOrmQueryExt::apply_filters`.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterCondition {
    /// String search filter.
    Search(SearchFilter),
    /// Range comparison (`gt`, `gte`, `lt`, `lte`, `between`).
    Range(RangeFilter<FilterScalar>),
    /// Date comparison with null handling.
    Date(DateFilter),
    /// Boolean equality.
    Boolean(bool),
    /// Numeric equality (`=` or `IN`).
    Numeric(Vec<FilterScalar>),
    /// Exact typed equality (`=` or `IN`, including UUIDs / IRIs).
    ExactScalars(Vec<FilterScalar>),
    /// Existence (`IS NOT NULL` when `true`, `IS NULL` when `false`).
    Exists(bool),
}

/// Trait implemented by macro-generated `{Resource}Filters` structs.
pub trait ResourceFilters: Default + Clone + Debug + Send + Sync + 'static {
    /// Generated `{Resource}Filterable` enum listing every filterable and sortable property.
    type Filterable: Copy + Eq + Hash + Debug + Send + Sync + 'static;

    /// Parses and validates all declared filters from `query`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on invalid filter values.
    fn parse_query(query: &QueryParams) -> Result<Self, ApiError>;

    /// Parses and validates `order[...]` query parameters for this resource.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on unknown sort keys or invalid directions.
    fn parse_order(query: &QueryParams) -> Result<OrderSpec<Self::Filterable>, ApiError>;

    /// Returns all active `(Filterable, FilterCondition)` entries for query-builder helpers.
    fn entries(&self) -> Vec<(Self::Filterable, FilterCondition)>;
}

/// Uninhabited filterable enum used by resources with no filterable or sortable properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoFilterable {}

/// Empty [`ResourceFilters`] implementation for resources with no filters or sortable properties.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NoFilters;

impl ResourceFilters for NoFilters {
    type Filterable = NoFilterable;

    fn parse_query(_query: &QueryParams) -> Result<Self, ApiError> {
        Ok(Self)
    }

    fn parse_order(query: &QueryParams) -> Result<OrderSpec<Self::Filterable>, ApiError> {
        parse_order_query(query, &[], |_| None)
    }

    fn entries(&self) -> Vec<(Self::Filterable, FilterCondition)> {
        Vec::new()
    }
}

/// Descriptor for a query parameter exposed by a [`CustomFilter`] (used in `hydra:search` and
/// OpenAPI documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterQueryParam {
    /// Query variable name (for example `"recent_days"`).
    pub variable: &'static str,
    /// Associated resource property name, if any.
    pub property: &'static str,
    /// Whether this query parameter is required.
    pub required: bool,
}

/// Extensibility trait for user-defined custom query filters.
///
/// Implement [`CustomFilter`] and attach it to a resource with
/// `#[api(custom_filter(name = "recent", filter = RecentBooksFilter))]` to expose a strongly typed
/// field on `{Resource}Filters`.
pub trait CustomFilter: Send + Sync + 'static {
    /// Strongly typed value stored on `{Resource}Filters`.
    type Value: Clone + Debug + Send + Sync + 'static;

    /// Query parameters advertised in `hydra:search` and OpenAPI.
    fn query_parameters() -> &'static [FilterQueryParam];

    /// Parses and validates the custom filter from incoming query parameters.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when the parameter value is invalid.
    fn parse(query: &QueryParams) -> Result<Option<Self::Value>, ApiError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StatusCode;

    #[test]
    fn parses_search_range_date_bool_numeric_and_exists_filters() {
        let q = QueryParams::parse(Some(
            "title=Dune&price%5Bgte%5D=10.50&price%5Bbetween%5D=5..20&\
             published_at%5Bafter%5D=2025-01-01&in_stock=true&year[]=1965&year[]=1951&\
             exists%5Bsummary%5D=false",
        ));

        let search = SearchFilter::parse(&q, "title", SearchStrategy::Partial, true).unwrap();
        assert_eq!(search.values, vec!["Dune"]);

        let range = RangeFilter::<Decimal>::parse(&q, "price").unwrap().unwrap();
        assert_eq!(range.gte, Some(Decimal::new(1050, 2)));
        assert_eq!(range.between, Some((Decimal::from(5), Decimal::from(20))));

        let date = DateFilter::parse(&q, "published_at", DateNullManagement::ExcludeNull)
            .unwrap()
            .unwrap();
        assert!(date.after.is_some());

        assert_eq!(
            BooleanFilter::parse(&q, "in_stock").unwrap(),
            Some(BooleanFilter(true))
        );
        assert_eq!(
            NumericFilter::<i32>::parse(&q, "year").unwrap(),
            Some(NumericFilter(vec![1965, 1951]))
        );
        assert_eq!(
            ExistsFilter::parse(&q, "summary").unwrap(),
            Some(ExistsFilter(false))
        );
    }

    #[test]
    fn rejects_invalid_filter_syntax_with_400() {
        let bad_range = QueryParams::parse(Some("price[between]=10-20"));
        assert_eq!(
            RangeFilter::<Decimal>::parse(&bad_range, "price")
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );

        let bad_date = QueryParams::parse(Some("published_at[after]=not-a-date"));
        assert_eq!(
            DateFilter::parse(&bad_date, "published_at", DateNullManagement::ExcludeNull)
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );

        let bad_bool = QueryParams::parse(Some("in_stock=maybe"));
        assert_eq!(
            BooleanFilter::parse(&bad_bool, "in_stock")
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
}

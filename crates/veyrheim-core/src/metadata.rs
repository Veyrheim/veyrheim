//! Static compile-time metadata describing API resources, operations, filters, relations, and
//! properties.
//!
//! `#[derive(ApiResource)]` generates a `'static` [`ResourceMetadata`] value for each resource.
//! The JSON-LD, Hydra, OpenAPI, validation, and HTTP routing layers all consume this single source
//! of truth without runtime reflection.

use crate::{DateNullManagement, SearchStrategy, SecurityExpr, SortDirection, StatusCode};

/// HTTP verb associated with an API operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    /// `GET`
    Get,
    /// `POST`
    Post,
    /// `PUT`
    Put,
    /// `PATCH`
    Patch,
    /// `DELETE`
    Delete,
}

impl HttpMethod {
    /// Returns the uppercase HTTP method name.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim_core::HttpMethod;
    ///
    /// assert_eq!(HttpMethod::Patch.as_str(), "PATCH");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// Kind of REST operation declared on an API resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationKind {
    /// Retrieve a single item (`GET /{path}/{id}`).
    Get,
    /// Retrieve a paginated collection (`GET /{path}`).
    GetCollection,
    /// Create a new item (`POST /{path}`).
    Post,
    /// Replace an existing item (`PUT /{path}/{id}`).
    Put,
    /// Partially update an existing item (`PATCH /{path}/{id}`).
    Patch,
    /// Remove an existing item (`DELETE /{path}/{id}`).
    Delete,
    /// User-defined custom HTTP operation.
    Custom,
}

impl OperationKind {
    /// Returns the default HTTP method for standard operations.
    pub const fn default_method(self) -> HttpMethod {
        match self {
            Self::Get | Self::GetCollection | Self::Custom => HttpMethod::Get,
            Self::Post => HttpMethod::Post,
            Self::Put => HttpMethod::Put,
            Self::Patch => HttpMethod::Patch,
            Self::Delete => HttpMethod::Delete,
        }
    }

    /// Returns the default HTTP success status code for standard operations.
    pub const fn default_status(self) -> StatusCode {
        match self {
            Self::Get | Self::GetCollection | Self::Put | Self::Patch | Self::Custom => {
                StatusCode::OK
            }
            Self::Post => StatusCode::CREATED,
            Self::Delete => StatusCode::NO_CONTENT,
        }
    }
}

/// Static Mercure real-time publishing configuration declared via `#[api(mercure)]` or
/// `#[api(mercure(...))]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MercureMetadata {
    /// Marks published updates as private (`private=on`) on the Mercure hub.
    pub private: bool,
    /// Also publishes updates to the resource's collection topic (`base_path`).
    pub include_collection: bool,
    /// Additional static topic IRIs to publish alongside the canonical resource IRI.
    pub topics: &'static [&'static str],
}

impl MercureMetadata {
    /// Default Mercure publishing configuration (`private: false`, `include_collection: true`).
    pub const DEFAULT: Self = Self {
        private: false,
        include_collection: true,
        topics: &[],
    };
}

/// Static HTTP caching directives declared via `#[api(cache(...))]` or
/// `App::default_cache_headers(...)`.
///
/// # Examples
///
/// ```
/// use veyrheim_core::CacheHeadersConfig;
///
/// let cfg = CacheHeadersConfig::DEFAULT;
/// assert!(cfg.etag);
/// assert_eq!(cfg.vary, &["Accept", "Authorization"]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheHeadersConfig {
    /// `Cache-Control: max-age=<seconds>`.
    pub max_age: Option<u32>,
    /// `Cache-Control: s-maxage=<seconds>`.
    pub shared_max_age: Option<u32>,
    /// `Cache-Control: stale-while-revalidate=<seconds>`.
    pub stale_while_revalidate: Option<u32>,
    /// `Cache-Control: stale-if-error=<seconds>`.
    pub stale_if_error: Option<u32>,
    /// Emits `public` when `Some(true)` or `private` when `Some(false)`.
    pub public: Option<bool>,
    /// HTTP header names emitted in `Vary`.
    pub vary: &'static [&'static str],
    /// Enables strong `ETag` generation and conditional `304 Not Modified` responses.
    pub etag: bool,
}

impl CacheHeadersConfig {
    /// Default caching config (`ETag` enabled, `Vary: Accept, Authorization`).
    pub const DEFAULT: Self = Self {
        max_age: None,
        shared_max_age: None,
        stale_while_revalidate: None,
        stale_if_error: None,
        public: None,
        vary: &["Accept", "Authorization"],
        etag: true,
    };
}

impl Default for CacheHeadersConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Static pagination defaults declared on a resource or operation.
///
/// # Examples
///
/// ```
/// use veyrheim_core::PaginationConfig;
///
/// let cfg = PaginationConfig::DEFAULT;
/// assert_eq!(cfg.items_per_page, 30);
/// assert!(!cfg.client_items_per_page);
/// ```
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationConfig {
    /// Default number of items returned per page when not overridden by the client.
    pub items_per_page: u64,
    /// Upper bound enforced when `client_items_per_page` is enabled.
    pub max_items_per_page: u64,
    /// Whether clients may specify `?itemsPerPage=N`.
    pub client_items_per_page: bool,
    /// Whether partial pagination (skipping `COUNT(*)`) is enabled by default.
    pub partial: bool,
    /// Whether clients may toggle `?partial=true|false`.
    pub client_partial: bool,
    /// Whether cursor-based pagination (`?cursor=...`) is enabled.
    pub cursor: bool,
}

impl PaginationConfig {
    /// Framework default pagination configuration (30 items per page, max 100, client override off).
    pub const DEFAULT: Self = Self {
        items_per_page: 30,
        max_items_per_page: 100,
        client_items_per_page: false,
        partial: false,
        client_partial: false,
        cursor: false,
    };
}

impl Default for PaginationConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// JSON Schema / OpenAPI primitive classification inferred from a resource property's Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropertyType {
    /// UTF-8 string (`String`, `&str`).
    String,
    /// Signed or unsigned integer (`i32`, `i64`, `u32`, `u64`, etc.).
    Integer,
    /// Floating-point number (`f32`, `f64`).
    Number,
    /// Boolean (`bool`).
    Boolean,
    /// RFC 3339 date-time string (`DateTime<Utc>`, etc.).
    DateTime,
    /// Exact decimal string/number (`rust_decimal::Decimal`).
    Decimal,
    /// UUID string (`uuid::Uuid`).
    Uuid,
    /// JSON-LD IRI string referencing another resource (`Iri<T>`).
    Iri,
    /// JSON array (`Vec<T>`).
    Array,
    /// Nested JSON object or embedded resource (`Embedded<T>`).
    Object,
}

/// Relation classification for a resource property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelationKind {
    /// Not a resource relation.
    None,
    /// Serialized and accepted as an IRI string (`Iri<T>`).
    Iri {
        /// Target resource Rust type name.
        target: &'static str,
    },
    /// Embedded inline resource or IRI fallback (`Embedded<T>`).
    Embedded {
        /// Target resource Rust type name.
        target: &'static str,
        /// Optional field-level max nesting depth.
        max_depth: Option<usize>,
    },
}

/// Filter kind advertised in [`ResourceMetadata`] for `hydra:search` and OpenAPI documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterKind {
    /// String search filter (`?field=value`).
    Search {
        /// Matching strategy.
        strategy: SearchStrategy,
        /// Whether matching is case-insensitive.
        case_insensitive: bool,
    },
    /// Exact typed equality filter (`?field=value`, including IRI relations).
    Exact,
    /// Range filter (`?field[gt]=...`, `[gte]`, `[lt]`, `[lte]`, `[between]`).
    Range,
    /// Date filter (`?field[before]=...`, `[strictly_before]`, `[after]`, `[strictly_after]`).
    Date {
        /// Null-handling mode.
        null_management: DateNullManagement,
    },
    /// Boolean equality filter (`?field=true|false`).
    Boolean,
    /// Numeric equality filter (`?field=42`).
    Numeric,
    /// Null-existence filter (`?exists[field]=true|false`).
    Exists,
    /// Order filter (`?order[field]=asc|desc`).
    Order,
    /// Sparse fieldset filter (`?properties[]=...`).
    Property,
    /// Custom user-defined filter parameter.
    Custom,
}

/// Compile-time descriptor for a single query filter variable advertised in `hydra:search` and
/// OpenAPI documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterMetadata {
    /// Query parameter variable name (for example `"title"`, `"price[gte]"`, `"order[title]"`).
    pub variable: &'static str,
    /// Associated API property name (for example `"title"`, `"price"`, `"author.name"`).
    pub property: &'static str,
    /// Filter classification.
    pub kind: FilterKind,
    /// Whether the filter variable is required.
    pub required: bool,
}

/// Compile-time metadata for a URI path variable declared on an operation or subresource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UriVariableMetadata {
    /// Variable placeholder name in the URI template (for example `"author_id"`).
    pub name: &'static str,
    /// Inferred schema type for OpenAPI documentation.
    pub property_type: PropertyType,
}

/// Compile-time metadata for a single property on an API resource.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyMetadata {
    /// Rust struct field identifier.
    pub name: &'static str,
    /// Serialized JSON property key (after applying any name converter).
    pub serialized_name: &'static str,
    /// Rust type expression as a string (for diagnostics and schema mapping).
    pub rust_type: &'static str,
    /// Inferred schema primitive classification.
    pub property_type: PropertyType,
    /// Optional JSON-LD property IRI (for example `"https://schema.org/name"`).
    pub iri: Option<&'static str>,
    /// Included in read DTO serialization.
    pub readable: bool,
    /// Accepted in write and merge-patch DTO deserialization.
    pub writable: bool,
    /// Marks the resource identifier field.
    pub identifier: bool,
    /// Whether the property must be present on `POST`/`PUT` writes.
    pub required: bool,
    /// Whether `null` is a valid value (`Option<T>`).
    pub nullable: bool,
    /// Whether this property can be used in `?order[...]`.
    pub sortable: bool,
    /// Relation classification (`None`, `Iri`, or `Embedded`).
    pub relation: RelationKind,
    /// Named normalization groups including this field (empty when using default `read`).
    pub read_groups: &'static [&'static str],
    /// Named denormalization groups including this field (empty when using default `write`).
    pub write_groups: &'static [&'static str],
    /// Optional property-level security expression controlling read visibility.
    pub security: Option<&'static SecurityExpr>,
}

/// Compile-time metadata for a single operation declared on an API resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationMetadata {
    /// Stable operation identifier (for example `"get_book"`, `"get_book_collection"`).
    pub name: &'static str,
    /// Standard or custom operation classification.
    pub kind: OperationKind,
    /// HTTP method handled by this operation.
    pub method: HttpMethod,
    /// Route URI template (for example `"/books"`, `"/books/{id}"`, or `"/authors/{author_id}/books"`).
    pub uri_template: &'static str,
    /// Default HTTP status code returned on success.
    pub status_code: StatusCode,
    /// Rust type name of the declared provider, if any.
    pub provider_type: Option<&'static str>,
    /// Rust type name of the declared processor, if any.
    pub processor_type: Option<&'static str>,
    /// Optional human-readable summary for OpenAPI / Hydra docs.
    pub summary: Option<&'static str>,
    /// Marks the operation as deprecated (emits `Deprecation: true` header and OpenAPI flag).
    pub deprecated: bool,
    /// Optional human-readable deprecation reason.
    pub deprecation_reason: Option<&'static str>,
    /// Optional RFC 8594 `Sunset` HTTP-date header value (for example `"Sat, 31 Dec 2026 23:59:59 GMT"`).
    pub sunset: Option<&'static str>,
    /// Validation groups active for write operations (defaults to `&["Default"]`).
    pub validation_groups: &'static [&'static str],
    /// Explicit URI path variables for subresources or custom templates.
    pub uri_variables: &'static [UriVariableMetadata],
    /// Whether this operation is a subresource route.
    pub is_subresource: bool,
    /// Optional pre-execution / post-read security expression.
    pub security: Option<&'static SecurityExpr>,
    /// Optional post-denormalization security expression (has access to new object + `previous_data`).
    pub security_post_denormalize: Option<&'static SecurityExpr>,
    /// Optional custom error detail emitted when a security rule denies access.
    pub security_message: Option<&'static str>,
    /// Marks the operation as asynchronous message-queue dispatch (`messenger`, defaults to `202 Accepted`).
    pub messenger: bool,
    /// Optional operation-level HTTP caching directives (overrides resource-level defaults).
    pub cache_headers: Option<CacheHeadersConfig>,
}

/// Complete compile-time metadata for an API resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceMetadata {
    /// Short public resource name (for example `"Book"`).
    pub short_name: &'static str,
    /// Fully qualified Rust type name (for diagnostics).
    pub rust_type_name: &'static str,
    /// Collection base path (for example `"/books"`).
    pub base_path: &'static str,
    /// Explicit JSON-LD `@type` IRIs (falls back to `short_name` when empty).
    pub jsonld_types: &'static [&'static str],
    /// Optional resource description for OpenAPI and Hydra documentation.
    pub description: Option<&'static str>,
    /// Declared resource properties in declaration order.
    pub properties: &'static [PropertyMetadata],
    /// Declared resource operations in declaration order.
    pub operations: &'static [OperationMetadata],
    /// Resource-level pagination defaults.
    pub pagination: PaginationConfig,
    /// Query filters advertised in `hydra:search` and OpenAPI.
    pub filters: &'static [FilterMetadata],
    /// Resource default ordering (serialized property names).
    pub default_order: &'static [(&'static str, SortDirection)],
    /// Whether `?properties[]=...` sparse fieldsets are enabled.
    pub property_filter_enabled: bool,
    /// Optional maximum embedding depth for nested [`crate::Embedded`] resources.
    pub max_depth: Option<usize>,
    /// Optional default resource-level security expression inherited by operations.
    pub security: Option<&'static SecurityExpr>,
    /// Optional Mercure real-time publishing configuration.
    pub mercure: Option<MercureMetadata>,
    /// Optional resource-level HTTP cache header configuration.
    pub cache_headers: Option<CacheHeadersConfig>,
}

impl ResourceMetadata {
    /// Returns the primary JSON-LD `@type` value for this resource.
    ///
    /// Uses the first entry of `jsonld_types` if present, otherwise falls back to `short_name`.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim_core::{PaginationConfig, ResourceMetadata};
    ///
    /// const META: ResourceMetadata = ResourceMetadata {
    ///     short_name: "Book",
    ///     rust_type_name: "Book",
    ///     base_path: "/books",
    ///     jsonld_types: &["https://schema.org/Book"],
    ///     description: None,
    ///     properties: &[],
    ///     operations: &[],
    ///     pagination: PaginationConfig::DEFAULT,
    ///     filters: &[],
    ///     default_order: &[],
    ///     property_filter_enabled: false,
    ///     max_depth: None,
    ///     security: None,
    ///     mercure: None,
    ///     cache_headers: None,
    /// };
    ///
    /// assert_eq!(META.primary_type(), "https://schema.org/Book");
    /// ```
    pub const fn primary_type(&self) -> &'static str {
        if let Some(first) = self.jsonld_types.first() {
            first
        } else {
            self.short_name
        }
    }

    /// Returns the first identifier property declared on this resource, if any.
    pub fn identifier_property(&self) -> Option<&'static PropertyMetadata> {
        self.properties.iter().find(|p| p.identifier)
    }

    /// Maps a Rust struct field name to its serialized JSON property name (or returns `rust_name`
    /// unchanged if not found).
    pub fn serialized_name_for<'a>(&self, rust_name: &'a str) -> &'a str {
        self.properties
            .iter()
            .find(|p| p.name == rust_name)
            .map_or(rust_name, |p| p.serialized_name)
    }
}

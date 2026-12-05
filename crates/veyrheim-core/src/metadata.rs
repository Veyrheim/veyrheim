//! Static compile-time metadata describing API resources, operations, and properties.
//!
//! `#[derive(ApiResource)]` generates a `'static` [`ResourceMetadata`] value for each resource.
//! The JSON-LD, Hydra, OpenAPI, and HTTP routing layers all consume this single source of truth
//! without runtime reflection.

use crate::StatusCode;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationConfig {
    /// Default number of items returned per page when not overridden by the client.
    pub items_per_page: u64,
    /// Upper bound enforced when `client_items_per_page` is enabled.
    pub max_items_per_page: u64,
    /// Whether clients may specify `?itemsPerPage=N`.
    pub client_items_per_page: bool,
}

impl PaginationConfig {
    /// Framework default pagination configuration (30 items per page, max 100, client override off).
    pub const DEFAULT: Self = Self {
        items_per_page: 30,
        max_items_per_page: 100,
        client_items_per_page: false,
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
    /// JSON array (`Vec<T>`).
    Array,
    /// Nested JSON object or custom type.
    Object,
}

/// Compile-time metadata for a single property on an API resource.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyMetadata {
    /// Rust struct field identifier.
    pub name: &'static str,
    /// Serialized JSON property key.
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
    /// Route URI template (for example `"/books"` or `"/books/{id}"`).
    pub uri_template: &'static str,
    /// Default HTTP status code returned on success.
    pub status_code: StatusCode,
    /// Rust type name of the declared provider, if any.
    pub provider_type: Option<&'static str>,
    /// Rust type name of the declared processor, if any.
    pub processor_type: Option<&'static str>,
    /// Optional human-readable summary for OpenAPI / Hydra docs.
    pub summary: Option<&'static str>,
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
}

//! Static compile-time metadata describing API resources, operations, filters, relations, and
//! properties.
//!
//! `#[derive(ApiResource)]` generates a `'static` [`ResourceMetadata`] value for each resource.
//! The JSON-LD, Hydra, OpenAPI, validation, and HTTP routing layers all consume this single source
//! of truth without runtime reflection.

use crate::core::{
    ConstraintViolation, DateNullManagement, SearchStrategy, SecurityExpr, SortDirection,
    StatusCode,
};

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
    /// use veyrheim::core::HttpMethod;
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

/// Static HTTP caching directives declared via `#[api(cache(...))]` or
/// `App::default_cache_headers(...)`.
///
/// # Examples
///
/// ```
/// use veyrheim::core::CacheHeadersConfig;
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
/// use veyrheim::core::PaginationConfig;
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
    /// Optional human-readable property description for OpenAPI and JSON Schema.
    pub description: Option<&'static str>,
    /// Optional example value string for OpenAPI documentation.
    pub example: Option<&'static str>,
}

/// Compile-time descriptor for a single field on a custom [`ApiDto`] input or output struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaFieldMetadata {
    /// Rust struct field identifier.
    pub name: &'static str,
    /// Serialized JSON property key.
    pub serialized_name: &'static str,
    /// Inferred schema primitive classification.
    pub property_type: PropertyType,
    /// Whether the field must be present in JSON payloads.
    pub required: bool,
    /// Whether `null` is accepted/emitted (`Option<T>`).
    pub nullable: bool,
    /// Optional human-readable field description (from `#[api(description = "...")]` or doc comments).
    pub description: Option<&'static str>,
    /// Optional example value string for OpenAPI documentation.
    pub example: Option<&'static str>,
    /// Optional referenced resource or DTO schema name (for `Iri<T>` or nested types).
    pub target_schema: Option<&'static str>,
}

/// Complete compile-time schema metadata for a custom input or output DTO deriving `ApiDto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DtoSchemaMetadata {
    /// Schema component name emitted under `components.schemas`.
    pub name: &'static str,
    /// Optional human-readable schema description.
    pub description: Option<&'static str>,
    /// Declared DTO fields in declaration order.
    pub fields: &'static [SchemaFieldMetadata],
}

impl DtoSchemaMetadata {
    /// Maps a Rust struct field name to its serialized JSON property name.
    pub fn serialized_name_for<'a>(&self, rust_name: &'a str) -> &'a str {
        self.fields
            .iter()
            .find(|f| f.name == rust_name)
            .map_or(rust_name, |f| f.serialized_name)
    }
}

/// Contract implemented by `#[derive(ApiDto)]` for custom operation `input` / `output` DTOs.
///
/// Exposes compile-time [`DtoSchemaMetadata`] for OpenAPI 3.1 schema generation and an optional
/// post-deserialization validation hook powered by `garde`.
pub trait ApiDto: Sized + Send + 'static {
    /// Static compile-time schema metadata describing this DTO.
    const SCHEMA: &'static DtoSchemaMetadata;

    /// Validates this DTO after JSON deserialization.
    ///
    /// # Errors
    ///
    /// Returns a list of [`ConstraintViolation`] entries when validation fails.
    fn validate_dto(&self) -> Result<(), Vec<ConstraintViolation>> {
        Ok(())
    }
}

/// Per-operation custom input/output [`DtoSchemaMetadata`] bindings collected at `App::resource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationDtoSchemas {
    /// Owning operation name (`OperationMetadata::name`).
    pub operation_name: &'static str,
    /// Optional custom input DTO schema (when `input = T` derives `ApiDto`).
    pub input: Option<&'static DtoSchemaMetadata>,
    /// Optional custom output DTO schema (when `output = T` derives `ApiDto`).
    pub output: Option<&'static DtoSchemaMetadata>,
    /// Whether the operation explicitly declared a custom `input = ...` type.
    pub has_custom_input: bool,
    /// Whether the operation explicitly declared a custom `output = ...` type.
    pub has_custom_output: bool,
}

/// Compile-time metadata for a single operation declared on an API resource.
#[allow(clippy::struct_excessive_bools)]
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
    /// Optional Markdown description for OpenAPI documentation.
    pub description: Option<&'static str>,
    /// Optional OpenAPI tag override for this operation.
    pub tag: Option<&'static str>,
    /// Marks the operation as deprecated (emits `Deprecation: true` header and OpenAPI flag).
    pub deprecated: bool,
    /// Optional human-readable deprecation reason.
    pub deprecation_reason: Option<&'static str>,
    /// Optional RFC 8594 `Sunset` HTTP-date header value (for example `"Sat, 31 Dec 2026 23:59:59 GMT"`).
    pub sunset: Option<&'static str>,
    /// Validation groups active for write operations (defaults to `&["Default"]`).
    pub validation_groups: &'static [&'static str],
    /// Normalization groups active for read serialization on this operation (empty for default).
    pub normalization_groups: &'static [&'static str],
    /// Denormalization groups active for write deserialization on this operation (empty for default).
    pub denormalization_groups: &'static [&'static str],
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
    /// Whether a typed Rust guard (`security_fn` or `security_post_denormalize_fn`) is attached.
    pub has_security_fn: bool,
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
    /// Optional default OpenAPI tag grouping operations for this resource.
    pub tag: Option<&'static str>,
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
    /// Optional maximum embedding depth for nested [`crate::core::Embedded`] resources.
    pub max_depth: Option<usize>,
    /// Optional default resource-level security expression inherited by operations.
    pub security: Option<&'static SecurityExpr>,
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
    /// use veyrheim::core::{PaginationConfig, ResourceMetadata};
    ///
    /// const META: ResourceMetadata = ResourceMetadata {
    ///     short_name: "Book",
    ///     rust_type_name: "Book",
    ///     base_path: "/books",
    ///     jsonld_types: &["https://schema.org/Book"],
    ///     description: None,
    ///     tag: None,
    ///     properties: &[],
    ///     operations: &[],
    ///     pagination: PaginationConfig::DEFAULT,
    ///     filters: &[],
    ///     default_order: &[],
    ///     property_filter_enabled: false,
    ///     max_depth: None,
    ///     security: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_method_and_operation_kind_defaults_cover_all_variants() {
        assert_eq!(HttpMethod::Get.as_str(), "GET");
        assert_eq!(HttpMethod::Post.as_str(), "POST");
        assert_eq!(HttpMethod::Put.as_str(), "PUT");
        assert_eq!(HttpMethod::Patch.as_str(), "PATCH");
        assert_eq!(HttpMethod::Delete.as_str(), "DELETE");

        assert_eq!(OperationKind::Get.default_method(), HttpMethod::Get);
        assert_eq!(
            OperationKind::GetCollection.default_method(),
            HttpMethod::Get
        );
        assert_eq!(OperationKind::Post.default_method(), HttpMethod::Post);
        assert_eq!(OperationKind::Put.default_method(), HttpMethod::Put);
        assert_eq!(OperationKind::Patch.default_method(), HttpMethod::Patch);
        assert_eq!(OperationKind::Delete.default_method(), HttpMethod::Delete);
        assert_eq!(OperationKind::Custom.default_method(), HttpMethod::Get);

        assert_eq!(OperationKind::Get.default_status(), StatusCode::OK);
        assert_eq!(
            OperationKind::GetCollection.default_status(),
            StatusCode::OK
        );
        assert_eq!(OperationKind::Post.default_status(), StatusCode::CREATED);
        assert_eq!(OperationKind::Put.default_status(), StatusCode::OK);
        assert_eq!(OperationKind::Patch.default_status(), StatusCode::OK);
        assert_eq!(
            OperationKind::Delete.default_status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(OperationKind::Custom.default_status(), StatusCode::OK);

        assert_eq!(CacheHeadersConfig::default(), CacheHeadersConfig::DEFAULT);
        assert_eq!(PaginationConfig::default(), PaginationConfig::DEFAULT);
    }

    #[test]
    fn resource_and_dto_metadata_helpers_resolve_types_ids_and_serialized_names() {
        static DTO_FIELDS: &[SchemaFieldMetadata] = &[SchemaFieldMetadata {
            name: "first_name",
            serialized_name: "firstName",
            property_type: PropertyType::String,
            required: true,
            nullable: false,
            description: None,
            example: None,
            target_schema: None,
        }];
        static PROPS: &[PropertyMetadata] = &[
            PropertyMetadata {
                name: "book_id",
                serialized_name: "id",
                rust_type: "Uuid",
                property_type: PropertyType::Uuid,
                iri: None,
                readable: true,
                writable: false,
                identifier: true,
                required: false,
                nullable: false,
                sortable: false,
                relation: RelationKind::None,
                read_groups: &[],
                write_groups: &[],
                security: None,
                description: None,
                example: None,
            },
            PropertyMetadata {
                name: "published_at",
                serialized_name: "publishedAt",
                rust_type: "DateTime<Utc>",
                property_type: PropertyType::DateTime,
                iri: None,
                readable: true,
                writable: true,
                identifier: false,
                required: false,
                nullable: true,
                sortable: true,
                relation: RelationKind::None,
                read_groups: &[],
                write_groups: &[],
                security: None,
                description: None,
                example: None,
            },
        ];

        let with_types = ResourceMetadata {
            short_name: "Book",
            rust_type_name: "Book",
            base_path: "/books",
            jsonld_types: &["https://schema.org/Book"],
            description: None,
            tag: None,
            properties: PROPS,
            operations: &[],
            pagination: PaginationConfig::DEFAULT,
            filters: &[],
            default_order: &[],
            property_filter_enabled: false,
            max_depth: None,
            security: None,
            cache_headers: None,
        };
        assert_eq!(with_types.primary_type(), "https://schema.org/Book");
        assert_eq!(with_types.identifier_property().unwrap().name, "book_id");
        assert_eq!(
            with_types.serialized_name_for("published_at"),
            "publishedAt"
        );
        assert_eq!(with_types.serialized_name_for("unknown"), "unknown");

        let without_types = ResourceMetadata {
            jsonld_types: &[],
            properties: &[],
            ..with_types
        };
        assert_eq!(without_types.primary_type(), "Book");
        assert!(without_types.identifier_property().is_none());

        let dto = DtoSchemaMetadata {
            name: "CreateUser",
            description: None,
            fields: DTO_FIELDS,
        };
        assert_eq!(dto.serialized_name_for("first_name"), "firstName");
        assert_eq!(dto.serialized_name_for("missing"), "missing");
    }
}

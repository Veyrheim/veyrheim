//! Core `ApiResource` contract, typed identifiers, and URI variable types.

use std::fmt::{Debug, Display};
use std::hash::Hash;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::core::{ApiError, ResourceFilters, ResourceMetadata, ValidateResource};

/// Trait implemented by valid resource identifier types (such as `uuid::Uuid`, `i32`, `i64`,
/// `u64`, `String`).
///
/// Identifiers must format cleanly into canonical IRI path segments and parse back from incoming
/// URI variables.
pub trait ResourceId: Clone + Debug + Display + Send + Sync + 'static {
    /// Parses an identifier value from a single raw URI path segment.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if `raw` cannot be parsed into `Self`.
    fn parse_id(raw: &str) -> Result<Self, ApiError>;
}

macro_rules! impl_resource_id {
    ($($ty:ty),* $(,)?) => {
        $(
            impl ResourceId for $ty {
                fn parse_id(raw: &str) -> Result<Self, ApiError> {
                    raw.parse::<Self>().map_err(|err| {
                        ApiError::bad_request(format!("Invalid resource identifier `{raw}`: {err}"))
                    })
                }
            }
        )*
    };
}

impl_resource_id!(
    i16,
    i32,
    i64,
    u16,
    u32,
    u64,
    isize,
    usize,
    String,
    uuid::Uuid
);

/// Marker trait for typed URI variable structures extracted from request paths.
pub trait UriVariables: Clone + Debug + Send + Sync + 'static {
    /// Parses the URI variables from a single raw path segment string.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when the path segment cannot be parsed into the target type.
    fn parse_single_segment(raw: &str) -> Result<Self, ApiError>;

    /// Parses the URI variables from named `(placeholder, raw_value)` path segments (used by
    /// subresources and composite keys).
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when any required segment is missing or invalid.
    fn parse_segments(segments: &[(&str, &str)]) -> Result<Self, ApiError> {
        match segments {
            [] => Self::parse_single_segment(""),
            [(_, value)] => Self::parse_single_segment(value),
            _ => Err(ApiError::bad_request(
                "Unexpected number of URI path segments for this resource.",
            )),
        }
    }
}

impl UriVariables for () {
    fn parse_single_segment(_raw: &str) -> Result<Self, ApiError> {
        Ok(())
    }

    fn parse_segments(_segments: &[(&str, &str)]) -> Result<Self, ApiError> {
        Ok(())
    }
}

/// Default [`UriVariables`] wrapper for resources with a single `#[api(identifier)]` field.
///
/// # Examples
///
/// ```
/// use veyrheim::core::{SingleId, UriVariables};
///
/// let vars = SingleId::<i32>::parse_single_segment("42").unwrap();
/// assert_eq!(*vars.id(), 42);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SingleId<Id> {
    /// Parsed identifier value extracted from `{id}`.
    pub id: Id,
}

impl<Id> SingleId<Id> {
    /// Creates a [`SingleId`] wrapping `id`.
    pub const fn new(id: Id) -> Self {
        Self { id }
    }

    /// Returns a reference to the wrapped identifier.
    pub const fn id(&self) -> &Id {
        &self.id
    }
}

impl<Id: ResourceId> UriVariables for SingleId<Id> {
    fn parse_single_segment(raw: &str) -> Result<Self, ApiError> {
        Id::parse_id(raw).map(Self::new)
    }
}

/// Core contract implemented by every API resource (typically via `#[derive(ApiResource)]`).
///
/// An [`ApiResource`] describes only the public API contract: static metadata, canonical IRI
/// construction, typed filter/order inputs, validation, and typed DTO conversions. It never
/// contains database or object-mapper state.
pub trait ApiResource: ValidateResource + Clone + Debug + Send + Sync + 'static {
    /// Identifier type (the field marked with `#[api(identifier)]`).
    type Id: ResourceId;

    /// Typed URI variables for item-level operations (defaults to [`SingleId<Self::Id>`]).
    type UriVariables: UriVariables;

    /// Generated `{Resource}Filterable` enum listing every filterable and sortable property.
    type Filterable: Copy + Eq + Hash + Debug + Send + Sync + 'static;

    /// Generated `{Resource}Filters` struct holding all parsed filter values.
    type Filters: ResourceFilters<Filterable = Self::Filterable>;

    /// Generated default read DTO containing readable properties.
    type ReadDto: Serialize + Send;

    /// Generated default write DTO used by `POST` and `PUT` operations.
    type WriteDto: DeserializeOwned + Send;

    /// Generated default merge-patch DTO used by `PATCH` (`application/merge-patch+json`).
    type PatchDto: DeserializeOwned + Send;

    /// Compile-time metadata describing this resource, its properties, filters, and operations.
    const METADATA: &'static ResourceMetadata;

    /// Returns a reference to this resource's identifier.
    fn id(&self) -> &Self::Id;

    /// Formats the canonical IRI for a given identifier (for example `"/books/019..."`).
    fn iri_from_id(id: &Self::Id) -> String {
        let base = Self::METADATA.base_path.trim_end_matches('/');
        format!("{base}/{id}")
    }

    /// Returns this resource's canonical IRI (for example `"/books/019..."`).
    fn iri(&self) -> String {
        Self::iri_from_id(self.id())
    }

    /// Projects this resource into its default typed read DTO.
    fn to_read_dto(&self) -> Self::ReadDto;

    /// Serializes this resource using the operation-specific normalization group DTO when
    /// configured, or falls back to [`Self::to_read_dto`].
    ///
    /// # Errors
    ///
    /// Returns `500 Internal Server Error` if DTO serialization fails.
    fn to_read_value_for_operation(&self, _operation_name: &str) -> Result<Value, ApiError> {
        serde_json::to_value(self.to_read_dto()).map_err(|err| {
            ApiError::internal(format!("Failed to serialize resource read DTO: {err}"))
        })
    }

    /// Builds a new resource instance from a write DTO (non-writable fields use `Default`).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if conversion fails.
    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError>;

    /// Deserializes a `POST` JSON-LD body using operation-specific denormalization groups when
    /// configured, or falls back to [`Self::WriteDto`].
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on malformed JSON, type mismatches, or invalid IRIs.
    fn from_write_bytes_for_operation(
        _operation_name: &str,
        bytes: &[u8],
    ) -> Result<Self, ApiError> {
        let dto: Self::WriteDto = serde_json::from_slice(bytes)
            .map_err(|err| ApiError::bad_request(format!("Invalid JSON-LD request body: {err}")))?;
        Self::from_write_dto(dto)
    }

    /// Replaces all writable fields on `self` from a full `PUT` write DTO while preserving
    /// non-writable fields (such as `id` or server-managed timestamps).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if applying the DTO fails.
    fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError>;

    /// Deserializes and applies a `PUT` JSON-LD body using operation-specific denormalization
    /// groups when configured, or falls back to [`Self::WriteDto`].
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on malformed JSON, missing required fields, or invalid IRIs.
    fn apply_write_bytes_for_operation(
        &mut self,
        _operation_name: &str,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        let dto: Self::WriteDto = serde_json::from_slice(bytes)
            .map_err(|err| ApiError::bad_request(format!("Invalid JSON-LD request body: {err}")))?;
        self.apply_write_dto(dto)
    }

    /// Applies an RFC 7396 merge-patch DTO onto this resource in place.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if the patch attempts to set a non-nullable field to `null`.
    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError>;

    /// Deserializes and applies a `PATCH` merge-patch body using operation-specific
    /// denormalization groups when configured, or falls back to [`Self::PatchDto`].
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` on malformed JSON, invalid IRIs, or `null` on non-nullable fields.
    fn apply_patch_bytes_for_operation(
        &mut self,
        _operation_name: &str,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        let dto: Self::PatchDto = serde_json::from_slice(bytes)
            .map_err(|err| ApiError::bad_request(format!("Invalid merge-patch payload: {err}")))?;
        self.apply_patch_dto(dto)
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::core::StatusCode;

    #[test]
    fn parses_uuid_v7_single_id_and_rejects_malformed_uuid() {
        let id = Uuid::now_v7();
        assert_eq!(id.get_version_num(), 7);

        let parsed = SingleId::<Uuid>::parse_single_segment(&id.to_string())
            .expect("valid uuid v7 must parse");
        assert_eq!(*parsed.id(), id);

        let err = SingleId::<Uuid>::parse_single_segment("not-a-uuid")
            .expect_err("malformed uuid must return 400");
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn uri_variables_parse_segments_for_unit_and_single_id() {
        assert_eq!(
            <() as UriVariables>::parse_single_segment("ignored").unwrap(),
            ()
        );
        assert_eq!(
            <() as UriVariables>::parse_segments(&[("a", "1"), ("b", "2")]).unwrap(),
            ()
        );

        let parsed = SingleId::<i32>::parse_segments(&[("id", "42")]).unwrap();
        assert_eq!(*parsed.id(), 42);

        let empty_err = SingleId::<i32>::parse_segments(&[]).unwrap_err();
        assert_eq!(empty_err.status(), StatusCode::BAD_REQUEST);

        let too_many_err = SingleId::<i32>::parse_segments(&[("a", "1"), ("b", "2")]).unwrap_err();
        assert_eq!(too_many_err.status(), StatusCode::BAD_REQUEST);
    }
}

//! Core `ApiResource` contract, typed identifiers, and URI variable types.

use std::fmt::{Debug, Display};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{ApiError, ResourceMetadata};

/// Trait implemented by valid resource identifier types (such as `i32`, `i64`, `u64`, `String`).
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

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::StatusCode;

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
}

/// Marker trait for typed URI variable structures extracted from request paths.
pub trait UriVariables: Clone + Debug + Send + Sync + 'static {
    /// Parses the URI variables from a single raw path segment string.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` when the path segment cannot be parsed into the target type.
    fn parse_single_segment(raw: &str) -> Result<Self, ApiError>;
}

impl UriVariables for () {
    fn parse_single_segment(_raw: &str) -> Result<Self, ApiError> {
        Ok(())
    }
}

/// Default [`UriVariables`] wrapper for resources with a single `#[api(identifier)]` field.
///
/// # Examples
///
/// ```
/// use veyrheim_core::{SingleId, UriVariables};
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
/// construction, and typed DTO conversions. It never contains database or object-mapper state.
pub trait ApiResource: Clone + Debug + Send + Sync + 'static {
    /// Identifier type (the field marked with `#[api(identifier)]`).
    type Id: ResourceId;

    /// Typed URI variables for item-level operations (defaults to [`SingleId<Self::Id>`]).
    type UriVariables: UriVariables;

    /// Generated read DTO containing only readable properties.
    type ReadDto: Serialize + Send;

    /// Generated write DTO used by `POST` (and `PUT`) operations.
    type WriteDto: DeserializeOwned + Send;

    /// Generated merge-patch DTO used by `PATCH` (`application/merge-patch+json`) operations.
    type PatchDto: DeserializeOwned + Send;

    /// Compile-time metadata describing this resource, its properties, and its operations.
    const METADATA: &'static ResourceMetadata;

    /// Returns a reference to this resource's identifier.
    fn id(&self) -> &Self::Id;

    /// Formats the canonical IRI for a given identifier (for example `"/books/42"`).
    fn iri_from_id(id: &Self::Id) -> String {
        let base = Self::METADATA.base_path.trim_end_matches('/');
        format!("{base}/{id}")
    }

    /// Returns this resource's canonical IRI (for example `"/books/42"`).
    fn iri(&self) -> String {
        Self::iri_from_id(self.id())
    }

    /// Projects this resource into its typed read DTO.
    fn to_read_dto(&self) -> Self::ReadDto;

    /// Builds a new resource instance from a write DTO (non-writable fields use `Default`).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if conversion fails.
    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError>;

    /// Applies an RFC 7396 merge-patch DTO onto this resource in place.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if the patch attempts to set a non-nullable field to `null`.
    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError>;
}

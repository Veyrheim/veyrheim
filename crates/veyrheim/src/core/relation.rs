//! Typed resource relation wrappers: [`Iri<T>`] and [`Embedded<T>`].

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::core::{ApiError, ApiResource, ResourceId};

/// Strongly typed IRI reference to a related [`ApiResource`] (for example `"/authors/019..."`).
///
/// - **Serialization:** always emits the canonical IRI string produced by `T::iri_from_id`.
/// - **Deserialization:** parses the incoming IRI string against `T::METADATA.base_path` and
///   `T::Id::parse_id`. Malformed IRIs or IRIs targeting another resource (for example `"/books/..."`
///   where `Iri<Author>` is expected) fail immediately with `400 Bad Request`.
/// - **Existence checks:** never issued implicitly by the framework; verify existence inside state
///   processors (e.g. via `crate::orm::ensure_iri_exists`).
pub struct Iri<T: ApiResource> {
    id: T::Id,
    _marker: PhantomData<fn() -> T>,
}

impl<T: ApiResource> Iri<T> {
    /// Constructs an [`Iri<T>`] from a typed target resource identifier.
    pub const fn from_id(id: T::Id) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// Parses and route-validates an IRI string against `T::METADATA.base_path`.
    ///
    /// # Errors
    ///
    /// Returns `400 Bad Request` if `iri` does not match `"{base_path}/{id}"` or if `{id}` cannot
    /// be parsed into `T::Id`.
    pub fn parse(iri: &str) -> Result<Self, ApiError> {
        let base = T::METADATA.base_path.trim_end_matches('/');
        let expected_prefix = format!("{base}/");
        let Some(raw_id) = iri.strip_prefix(&expected_prefix) else {
            return Err(ApiError::bad_request(format!(
                "Invalid IRI `{iri}` for `{}`; expected a path starting with `{expected_prefix}`.",
                T::METADATA.short_name
            )));
        };
        if raw_id.is_empty() || raw_id.contains('/') {
            return Err(ApiError::bad_request(format!(
                "Invalid IRI `{iri}` for `{}`; expected a single identifier segment after `{expected_prefix}`.",
                T::METADATA.short_name
            )));
        }
        let id = T::Id::parse_id(raw_id)?;
        Ok(Self::from_id(id))
    }

    /// Returns a reference to the underlying target resource identifier.
    pub const fn id(&self) -> &T::Id {
        &self.id
    }

    /// Consumes this [`Iri<T>`] and returns the underlying identifier.
    pub fn into_id(self) -> T::Id {
        self.id
    }

    /// Formats the canonical IRI string (for example `"/authors/019..."`).
    pub fn as_iri(&self) -> String {
        T::iri_from_id(&self.id)
    }
}

#[allow(clippy::expl_impl_clone_on_copy)]
impl<T: ApiResource> Clone for Iri<T> {
    fn clone(&self) -> Self {
        Self::from_id(self.id.clone())
    }
}

impl<T: ApiResource> Copy for Iri<T> where T::Id: Copy {}

impl<T: ApiResource> Default for Iri<T>
where
    T::Id: Default,
{
    fn default() -> Self {
        Self::from_id(T::Id::default())
    }
}

impl<T: ApiResource> PartialEq for Iri<T>
where
    T::Id: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: ApiResource> Eq for Iri<T> where T::Id: Eq {}

impl<T: ApiResource> Hash for Iri<T>
where
    T::Id: Hash,
{
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T: ApiResource> fmt::Debug for Iri<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Iri").field(&self.as_iri()).finish()
    }
}

impl<T: ApiResource> fmt::Display for Iri<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_iri())
    }
}

impl<T: ApiResource> Serialize for Iri<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.as_iri())
    }
}

impl<'de, T: ApiResource> Deserialize<'de> for Iri<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(|err| D::Error::custom(err.detail()))
    }
}

/// Relation wrapper that serializes either inline as a JSON-LD object ([`Embedded::Loaded`]) or as
/// a compact IRI string ([`Embedded::Reference`]).
///
/// Providers explicitly decide whether to hydrate the related resource (`Embedded::loaded`) or emit
/// an IRI reference (`Embedded::reference`). When nested embedding exceeds the resource's
/// configured `max_depth`, `veyrheim-jsonld` automatically compacts deeper embedded objects to
/// their `@id` IRI string.
#[derive(Clone, Debug)]
pub enum Embedded<T: ApiResource> {
    /// Fully loaded inline resource serialized with `@id`, `@type`, and its read DTO properties.
    Loaded(Box<T>),
    /// Unloaded IRI reference serialized as a string (`"/authors/..."`).
    Reference(Iri<T>),
}

impl<T: ApiResource> Embedded<T> {
    /// Wraps a hydrated related resource for inline JSON-LD serialization.
    pub fn loaded(resource: T) -> Self {
        Self::Loaded(Box::new(resource))
    }

    /// Wraps an [`Iri<T>`] reference without embedding the full object.
    pub const fn reference(iri: Iri<T>) -> Self {
        Self::Reference(iri)
    }

    /// Wraps a target resource identifier as an [`Embedded::Reference`].
    pub const fn from_id(id: T::Id) -> Self {
        Self::Reference(Iri::from_id(id))
    }

    /// Returns the embedded resource if loaded.
    pub fn as_loaded(&self) -> Option<&T> {
        match self {
            Self::Loaded(item) => Some(item),
            Self::Reference(_) => None,
        }
    }

    /// Returns a reference to the related resource's identifier.
    pub fn id(&self) -> &T::Id {
        match self {
            Self::Loaded(item) => item.id(),
            Self::Reference(iri) => iri.id(),
        }
    }

    /// Returns an [`Iri<T>`] pointing to the related resource.
    pub fn iri(&self) -> Iri<T> {
        Iri::from_id(self.id().clone())
    }
}

impl<T: ApiResource> Default for Embedded<T>
where
    T::Id: Default,
{
    fn default() -> Self {
        Self::Reference(Iri::default())
    }
}

impl<T: ApiResource> PartialEq for Embedded<T>
where
    T: PartialEq,
    T::Id: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Loaded(a), Self::Loaded(b)) => a == b,
            (Self::Reference(a), Self::Reference(b)) => a == b,
            _ => false,
        }
    }
}

impl<T: ApiResource> Eq for Embedded<T>
where
    T: Eq,
    T::Id: Eq,
{
}

impl<T: ApiResource> Serialize for Embedded<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Reference(iri) => iri.serialize(serializer),
            Self::Loaded(resource) => {
                let mut map = Map::new();
                map.insert("@id".to_owned(), Value::String(resource.iri()));
                let ty_val = match T::METADATA.jsonld_types {
                    [] => Value::String(T::METADATA.short_name.to_owned()),
                    [single] => Value::String((*single).to_owned()),
                    many => Value::Array(
                        many.iter()
                            .map(|s| Value::String((*s).to_owned()))
                            .collect(),
                    ),
                };
                map.insert("@type".to_owned(), ty_val);

                let dto = serde_json::to_value(resource.to_read_dto())
                    .map_err(serde::ser::Error::custom)?;
                if let Value::Object(fields) = dto {
                    for (k, v) in fields {
                        map.insert(k, v);
                    }
                }
                Value::Object(map).serialize(serializer)
            }
        }
    }
}

impl<'de, T: ApiResource> Deserialize<'de> for Embedded<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Iri::<T>::deserialize(deserializer).map(Self::Reference)
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

    use super::*;
    use crate::core::{
        NoFilterable, NoFilters, PaginationConfig, ResourceMetadata, SingleId, StatusCode,
        ValidateResource,
    };

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct DummyAuthor {
        id: Uuid,
        name: String,
    }

    #[derive(Serialize)]
    struct DummyAuthorRead {
        id: Uuid,
        name: String,
    }

    #[derive(Deserialize)]
    struct DummyAuthorWrite {
        name: String,
    }

    impl ValidateResource for DummyAuthor {}

    impl ApiResource for DummyAuthor {
        type Id = Uuid;
        type UriVariables = SingleId<Uuid>;
        type Filterable = NoFilterable;
        type Filters = NoFilters;
        type ReadDto = DummyAuthorRead;
        type WriteDto = DummyAuthorWrite;
        type PatchDto = DummyAuthorWrite;

        const METADATA: &'static ResourceMetadata = &ResourceMetadata {
            short_name: "Author",
            rust_type_name: "DummyAuthor",
            base_path: "/authors",
            jsonld_types: &["https://schema.org/Person"],
            description: None,
            tag: None,
            properties: &[],
            operations: &[],
            pagination: PaginationConfig::DEFAULT,
            filters: &[],
            default_order: &[],
            property_filter_enabled: false,
            max_depth: None,
            security: None,
            cache_headers: None,
        };

        fn id(&self) -> &Self::Id {
            &self.id
        }

        fn to_read_dto(&self) -> Self::ReadDto {
            DummyAuthorRead {
                id: self.id,
                name: self.name.clone(),
            }
        }

        fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
            Ok(Self {
                id: Uuid::now_v7(),
                name: dto.name,
            })
        }

        fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
            self.name = dto.name;
            Ok(())
        }

        fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
            self.name = dto.name;
            Ok(())
        }
    }

    #[test]
    fn iri_roundtrips_and_rejects_foreign_or_malformed_iris() {
        let id = Uuid::now_v7();
        let iri = Iri::<DummyAuthor>::from_id(id);
        let expected = format!("/authors/{id}");
        assert_eq!(iri.as_iri(), expected);

        let json = serde_json::to_string(&iri).expect("serialize");
        assert_eq!(json, format!("\"{expected}\""));

        let parsed: Iri<DummyAuthor> = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, iri);

        // Foreign route rejected with 400
        let foreign =
            Iri::<DummyAuthor>::parse(&format!("/books/{id}")).expect_err("foreign IRI must fail");
        assert_eq!(foreign.status(), StatusCode::BAD_REQUEST);

        // Malformed ID rejected with 400
        let bad =
            Iri::<DummyAuthor>::parse("/authors/not-a-uuid").expect_err("malformed UUID must fail");
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn embedded_serializes_inline_when_loaded_and_iri_when_reference() {
        let id = Uuid::now_v7();
        let author = DummyAuthor {
            id,
            name: "Frank Herbert".to_owned(),
        };

        let loaded = serde_json::to_value(Embedded::loaded(author)).expect("serialize loaded");
        assert_eq!(loaded["@id"], format!("/authors/{id}"));
        assert_eq!(loaded["@type"], "https://schema.org/Person");
        assert_eq!(loaded["name"], "Frank Herbert");

        let reference =
            serde_json::to_value(Embedded::<DummyAuthor>::from_id(id)).expect("serialize ref");
        assert_eq!(reference, Value::String(format!("/authors/{id}")));
    }

    #[test]
    fn iri_and_embedded_helpers_and_error_branches() {
        use std::collections::HashSet;

        let id = Uuid::now_v7();
        let iri = Iri::<DummyAuthor>::from_id(id);
        assert_eq!(iri.to_string(), format!("/authors/{id}"));
        assert!(format!("{iri:?}").contains("/authors/"));
        assert_eq!(iri.into_id(), id);
        assert_eq!(Iri::<DummyAuthor>::default().id(), &Uuid::nil());

        let mut set = HashSet::new();
        set.insert(iri);
        assert!(set.contains(&Iri::<DummyAuthor>::from_id(id)));

        assert_eq!(
            Iri::<DummyAuthor>::parse("/authors/").unwrap_err().status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            Iri::<DummyAuthor>::parse(&format!("/authors/{id}/extra"))
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );

        let loaded = Embedded::loaded(DummyAuthor {
            id,
            name: "Ursula".to_owned(),
        });
        assert_eq!(loaded.as_loaded().unwrap().name, "Ursula");
        assert_eq!(loaded.id(), &id);
        assert_eq!(loaded.iri(), iri);

        let ref_emb = Embedded::<DummyAuthor>::reference(iri);
        assert!(ref_emb.as_loaded().is_none());
        assert_eq!(ref_emb.id(), &id);
        assert_eq!(ref_emb.iri(), iri);
        assert_ne!(loaded, ref_emb);
        assert_eq!(
            Embedded::<DummyAuthor>::default(),
            Embedded::from_id(Uuid::nil())
        );

        let de: Embedded<DummyAuthor> =
            serde_json::from_str(&format!("\"/authors/{id}\"")).expect("deserialize embedded ref");
        assert_eq!(de, ref_emb);
    }
}

//! Helpers for IRI existence validation and URI-variable primary key lookups in `veyrheim-orm`.

use crate::core::{ApiError, ApiResource, ConstraintViolation, Iri, SingleId};
use sea_orm::{ConnectionTrait, EntityTrait, PrimaryKeyTrait};

use crate::orm::error::OrmResultExt;

/// Verifies that the entity referenced by `iri` exists in `db`, returning the loaded model or a
/// `422 Unprocessable Entity` [`ConstraintViolation`] pointing at `field_name`.
///
/// Use this inside state processors to validate foreign [`Iri<R>`] references without adding
/// persistence logic to API resources.
///
/// # Errors
///
/// Returns `422 Unprocessable Entity` if the referenced entity does not exist, or an [`ApiError`]
/// converted from [`sea_orm::DbErr`] on database failure.
pub async fn ensure_iri_exists<E, R, C>(
    iri: &Iri<R>,
    db: &C,
    field_name: &str,
) -> Result<E::Model, ApiError>
where
    E: EntityTrait,
    R: ApiResource,
    R::Id: Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    C: ConnectionTrait,
{
    let id: <E::PrimaryKey as PrimaryKeyTrait>::ValueType = iri.id().clone().into();
    E::find_by_id(id)
        .one(db)
        .await
        .into_api_error()?
        .ok_or_else(|| {
            ApiError::validation(vec![ConstraintViolation::new(
                field_name,
                format!(
                    "Referenced {} `{}` does not exist.",
                    R::METADATA.short_name,
                    iri
                ),
            )])
        })
}

/// Convenience helper loading a single entity model by [`SingleId<Id>`] URI variables.
///
/// # Errors
///
/// Returns an [`ApiError`] converted from [`sea_orm::DbErr`] on database failure.
pub async fn find_by_uri_variables<E, Id, C>(
    vars: &SingleId<Id>,
    db: &C,
) -> Result<Option<E::Model>, ApiError>
where
    E: EntityTrait,
    Id: Clone + Into<<E::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    C: ConnectionTrait,
{
    E::find_by_id(vars.id().clone().into())
        .one(db)
        .await
        .into_api_error()
}

//! Conversions from [`sea_orm::DbErr`] into [`veyrheim_core::ApiError`].

use sea_orm::DbErr;
use veyrheim_core::ApiError;

/// Converts a [`sea_orm::DbErr`] into an appropriate [`ApiError`].
///
/// Mapping summary:
/// - [`DbErr::RecordNotFound`] / [`DbErr::RecordNotUpdated`] → `404 Not Found`
/// - [`DbErr::RecordNotInserted`] → `409 Conflict`
/// - [`DbErr::AccessDenied`] → `403 Forbidden`
/// - [`DbErr::Type`] / [`DbErr::Json`] → `400 Bad Request`
/// - All other database errors → `500 Internal Server Error`
///
/// # Examples
///
/// ```
/// use sea_orm::DbErr;
/// use veyrheim_core::StatusCode;
/// use veyrheim_seaorm::db_err_to_api_error;
///
/// let err = db_err_to_api_error(DbErr::RecordNotFound("book 42".to_owned()));
/// assert_eq!(err.status(), StatusCode::NOT_FOUND);
/// ```
pub fn db_err_to_api_error(err: DbErr) -> ApiError {
    match err {
        DbErr::RecordNotFound(msg) => ApiError::not_found(msg),
        DbErr::RecordNotUpdated => ApiError::not_found("The target record was not found."),
        DbErr::RecordNotInserted => {
            ApiError::conflict("The record could not be inserted due to a conflict.")
        }
        DbErr::AccessDenied {
            permission,
            resource,
        } => ApiError::forbidden(format!(
            "Access denied: cannot perform `{permission}` on `{resource}`."
        )),
        DbErr::Type(msg) | DbErr::Json(msg) => ApiError::bad_request(msg),
        other => ApiError::internal(other.to_string()),
    }
}

/// Extension trait for converting `Result<T, DbErr>` into `Result<T, ApiError>` ergonomically
/// inside SeaORM state providers and processors.
///
/// # Examples
///
/// ```
/// use sea_orm::DbErr;
/// use veyrheim_core::StatusCode;
/// use veyrheim_seaorm::SeaOrmResultExt;
///
/// let res: Result<(), DbErr> = Err(DbErr::RecordNotInserted);
/// let api_err = res.into_api_error().unwrap_err();
/// assert_eq!(api_err.status(), StatusCode::CONFLICT);
/// ```
pub trait SeaOrmResultExt<T> {
    /// Maps a [`DbErr`] error into [`ApiError`] via [`db_err_to_api_error`].
    ///
    /// # Errors
    ///
    /// Returns the converted [`ApiError`] when `self` is `Err`.
    fn into_api_error(self) -> Result<T, ApiError>;
}

impl<T> SeaOrmResultExt<T> for Result<T, DbErr> {
    fn into_api_error(self) -> Result<T, ApiError> {
        self.map_err(db_err_to_api_error)
    }
}

#[cfg(test)]
mod tests {
    use veyrheim_core::StatusCode;

    use super::*;

    #[test]
    fn maps_common_db_errors_to_expected_http_statuses() {
        assert_eq!(
            db_err_to_api_error(DbErr::RecordNotFound("missing".into())).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            db_err_to_api_error(DbErr::RecordNotUpdated).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            db_err_to_api_error(DbErr::RecordNotInserted).status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Type("bad type".into())).status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Custom("boom".into())).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}

//! Conversions from [`sea_orm::DbErr`] into [`veyrheim_core::ApiError`].

use sea_orm::{DbErr, SqlErr};
use veyrheim_core::{ApiError, StatusCode};

/// Converts a [`sea_orm::DbErr`] into an appropriate [`ApiError`].
///
/// Mapping summary:
/// - [`DbErr::RecordNotFound`] / [`DbErr::RecordNotUpdated`] → `404 Not Found`
/// - [`DbErr::RecordNotInserted`] → `409 Conflict`
/// - Unique or foreign-key SQL constraint violations (typed via [`DbErr::sql_err`] across SQLite,
///   PostgreSQL, and MySQL) → `409 Conflict`
/// - `NOT NULL` or `CHECK` SQL constraint violations → `422 Unprocessable Entity`
/// - [`DbErr::AccessDenied`] → `403 Forbidden`
/// - [`DbErr::Type`] / [`DbErr::Json`] → `400 Bad Request`
/// - All other database errors → `500 Internal Server Error` (without leaking raw SQL text)
///
/// # Examples
///
/// ```
/// use sea_orm::DbErr;
/// use veyrheim_core::StatusCode;
/// use veyrheim_orm::db_err_to_api_error;
///
/// let err = db_err_to_api_error(DbErr::RecordNotFound("book 42".to_owned()));
/// assert_eq!(err.status(), StatusCode::NOT_FOUND);
/// ```
pub fn db_err_to_api_error(err: DbErr) -> ApiError {
    match err.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(_)) => {
            return ApiError::conflict("A record with the same unique value already exists.");
        }
        Some(SqlErr::ForeignKeyConstraintViolation(_)) => {
            return ApiError::conflict(
                "The operation violates a foreign-key reference constraint.",
            );
        }
        _ => {}
    }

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
        DbErr::Exec(runtime_err) | DbErr::Query(runtime_err) => {
            classify_runtime_error(&runtime_err.to_string())
        }
        _ => ApiError::internal("An unexpected database error occurred."),
    }
}

fn classify_runtime_error(raw: &str) -> ApiError {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("unique constraint failed")
        || lower.contains("duplicate key value violates unique constraint")
        || lower.contains("duplicate entry")
    {
        return ApiError::conflict("A record with the same unique value already exists.");
    }
    if lower.contains("foreign key constraint failed")
        || lower.contains("violates foreign key constraint")
        || lower.contains("a foreign key constraint fails")
    {
        return ApiError::conflict("The operation violates a foreign-key reference constraint.");
    }
    if lower.contains("not null constraint failed")
        || lower.contains("check constraint failed")
        || lower.contains("violates not-null constraint")
        || lower.contains("violates check constraint")
        || lower.contains("cannot be null")
        || lower.contains("check constraint '")
        || lower.contains("is violated")
    {
        return ApiError::custom(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unprocessable Entity",
            "The submitted data violates a database integrity constraint.",
        );
    }
    if lower.contains("database is locked") || lower.contains("database table is locked") {
        return ApiError::conflict("The resource is busy due to a concurrent write; please retry.");
    }
    ApiError::internal("An unexpected database error occurred.")
}

/// Extension trait for converting `Result<T, DbErr>` into `Result<T, ApiError>` ergonomically
/// inside ORM state providers and processors.
///
/// # Examples
///
/// ```
/// use sea_orm::DbErr;
/// use veyrheim_core::StatusCode;
/// use veyrheim_orm::OrmResultExt;
///
/// let res: Result<(), DbErr> = Err(DbErr::RecordNotInserted);
/// let api_err = res.into_api_error().unwrap_err();
/// assert_eq!(api_err.status(), StatusCode::CONFLICT);
/// ```
pub trait OrmResultExt<T> {
    /// Maps a [`DbErr`] error into [`ApiError`] via [`db_err_to_api_error`].
    ///
    /// # Errors
    ///
    /// Returns the converted [`ApiError`] when `self` is `Err`.
    fn into_api_error(self) -> Result<T, ApiError>;
}

impl<T> OrmResultExt<T> for Result<T, DbErr> {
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
            db_err_to_api_error(DbErr::Json("bad json".into())).status(),
            StatusCode::BAD_REQUEST
        );
        let denied = db_err_to_api_error(DbErr::AccessDenied {
            permission: "DELETE".to_owned(),
            resource: "orders".to_owned(),
        });
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        assert!(denied.detail().contains("DELETE"));
        assert!(denied.detail().contains("orders"));
        assert_eq!(
            db_err_to_api_error(DbErr::Exec(sea_orm::RuntimeErr::Internal(
                "database is locked".to_owned()
            )))
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Query(sea_orm::RuntimeErr::Internal(
                "database table is locked".to_owned()
            )))
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Custom("boom".into())).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Exec(sea_orm::RuntimeErr::Internal(
                "UNIQUE constraint failed: users.email".to_owned()
            )))
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Exec(sea_orm::RuntimeErr::Internal(
                "FOREIGN KEY constraint failed".to_owned()
            )))
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Exec(sea_orm::RuntimeErr::Internal(
                "CHECK constraint failed: price >= 0".to_owned()
            )))
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            db_err_to_api_error(DbErr::Exec(sea_orm::RuntimeErr::Internal(
                "Column 'email' cannot be null".to_owned()
            )))
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let redacted = db_err_to_api_error(DbErr::Query(sea_orm::RuntimeErr::Internal(
            "syntax error near SELECT secret_table_23505".to_owned(),
        )));
        assert_eq!(redacted.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!redacted.detail().contains("secret_table"));
    }
}

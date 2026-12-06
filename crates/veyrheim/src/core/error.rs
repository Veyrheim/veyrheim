//! Transport-agnostic error types, HTTP status codes, and constraint violations.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Transport-agnostic HTTP status code wrapper.
///
/// `veyrheim-core` intentionally avoids depending on the `http` crate; HTTP transport adapters
/// such as `veyrheim-http` convert [`StatusCode`] via [`StatusCode::as_u16`].
///
/// # Examples
///
/// ```
/// use veyrheim::core::StatusCode;
///
/// assert_eq!(StatusCode::NOT_FOUND.as_u16(), 404);
/// assert_eq!(StatusCode::CREATED.canonical_reason(), "Created");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StatusCode(u16);

impl StatusCode {
    /// `200 OK`
    pub const OK: Self = Self(200);
    /// `201 Created`
    pub const CREATED: Self = Self(201);
    /// `204 No Content`
    pub const NO_CONTENT: Self = Self(204);
    /// `400 Bad Request`
    pub const BAD_REQUEST: Self = Self(400);
    /// `401 Unauthorized`
    pub const UNAUTHORIZED: Self = Self(401);
    /// `403 Forbidden`
    pub const FORBIDDEN: Self = Self(403);
    /// `404 Not Found`
    pub const NOT_FOUND: Self = Self(404);
    /// `405 Method Not Allowed`
    pub const METHOD_NOT_ALLOWED: Self = Self(405);
    /// `406 Not Acceptable`
    pub const NOT_ACCEPTABLE: Self = Self(406);
    /// `409 Conflict`
    pub const CONFLICT: Self = Self(409);
    /// `415 Unsupported Media Type`
    pub const UNSUPPORTED_MEDIA_TYPE: Self = Self(415);
    /// `422 Unprocessable Entity`
    pub const UNPROCESSABLE_ENTITY: Self = Self(422);
    /// `500 Internal Server Error`
    pub const INTERNAL_SERVER_ERROR: Self = Self(500);

    /// Creates a [`StatusCode`] from a numeric HTTP status code.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim::core::StatusCode;
    ///
    /// assert_eq!(StatusCode::from_u16(418).as_u16(), 418);
    /// ```
    pub const fn from_u16(code: u16) -> Self {
        Self(code)
    }

    /// Returns the numeric HTTP status code.
    pub const fn as_u16(self) -> u16 {
        self.0
    }

    /// Returns a human-readable canonical reason phrase for common HTTP status codes.
    pub const fn canonical_reason(self) -> &'static str {
        match self.0 {
            200 => "OK",
            201 => "Created",
            204 => "No Content",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            406 => "Not Acceptable",
            409 => "Conflict",
            415 => "Unsupported Media Type",
            422 => "Unprocessable Entity",
            500 => "Internal Server Error",
            _ => "Error",
        }
    }
}

impl fmt::Display for StatusCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A single validation constraint violation associated with a property path.
///
/// Serialized inside Hydra `ConstraintViolation` error responses with camelCase field names
/// (`propertyPath` and `message`).
///
/// # Examples
///
/// ```
/// use veyrheim::core::ConstraintViolation;
///
/// let violation = ConstraintViolation::new("title", "must not be empty");
/// assert_eq!(violation.property_path, "title");
/// assert_eq!(violation.message, "must not be empty");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintViolation {
    /// Serialized API property path (for example `"title"` or `"author.name"`).
    pub property_path: String,
    /// Human-readable description of the violated constraint.
    pub message: String,
}

impl ConstraintViolation {
    /// Creates a new [`ConstraintViolation`].
    pub fn new(property_path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            property_path: property_path.into(),
            message: message.into(),
        }
    }
}

/// Structured API error converted into a Hydra `hydra:Error` (or `ConstraintViolation`) response
/// carrying RFC 9457 Problem Details fields.
///
/// State providers and processors return [`ApiError`] for domain, persistence, and validation
/// failures.
///
/// # Examples
///
/// ```
/// use veyrheim::core::{ApiError, StatusCode};
///
/// let err = ApiError::not_found("Book 42 was not found");
/// assert_eq!(err.status(), StatusCode::NOT_FOUND);
/// assert_eq!(err.detail(), "Book 42 was not found");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{title}: {detail} (status {status})")]
pub struct ApiError {
    status: StatusCode,
    title: String,
    detail: String,
    error_type: String,
    violations: Vec<ConstraintViolation>,
}

impl ApiError {
    /// Creates a custom [`ApiError`] with an explicit HTTP status code, title, and detail.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim::core::{ApiError, StatusCode};
    ///
    /// let err = ApiError::custom(
    ///     StatusCode::CONFLICT,
    ///     "ISBN already exists",
    ///     "A book with ISBN 978-0441172719 is already registered.",
    /// );
    /// assert_eq!(err.status(), StatusCode::CONFLICT);
    /// ```
    pub fn custom(status: StatusCode, title: impl Into<String>, detail: impl Into<String>) -> Self {
        let code = status.as_u16();
        Self {
            status,
            title: title.into(),
            detail: detail.into(),
            error_type: format!("/errors/{code}"),
            violations: Vec::new(),
        }
    }

    /// Overrides the RFC 9457 `type` URI reference on this error.
    #[must_use]
    pub fn with_type(mut self, error_type: impl Into<String>) -> Self {
        self.error_type = error_type.into();
        self
    }

    /// Creates a `400 Bad Request` error.
    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::BAD_REQUEST, "Bad Request", detail)
    }

    /// Creates a `401 Unauthorized` error.
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::UNAUTHORIZED, "Unauthorized", detail)
    }

    /// Creates a `403 Forbidden` error.
    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::FORBIDDEN, "Forbidden", detail)
    }

    /// Creates a `404 Not Found` error.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::NOT_FOUND, "Not Found", detail)
    }

    /// Creates a `406 Not Acceptable` error.
    pub fn not_acceptable(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::NOT_ACCEPTABLE, "Not Acceptable", detail)
    }

    /// Creates a `409 Conflict` error.
    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::custom(StatusCode::CONFLICT, "Conflict", detail)
    }

    /// Creates a `415 Unsupported Media Type` error.
    pub fn unsupported_media_type(detail: impl Into<String>) -> Self {
        Self::custom(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Unsupported Media Type",
            detail,
        )
    }

    /// Creates a `422 Unprocessable Entity` validation error carrying constraint violations.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim::core::{ApiError, ConstraintViolation, StatusCode};
    ///
    /// let err = ApiError::validation(vec![ConstraintViolation::new("title", "too short")]);
    /// assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
    /// assert_eq!(err.violations().len(), 1);
    /// ```
    pub fn validation(violations: Vec<ConstraintViolation>) -> Self {
        let detail = if violations.is_empty() {
            "Validation failed".to_owned()
        } else {
            violations
                .iter()
                .map(|v| format!("{}: {}", v.property_path, v.message))
                .collect::<Vec<_>>()
                .join("\n")
        };

        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            title: "An error occurred".to_owned(),
            detail,
            error_type: "/validation_errors/constraint_violation".to_owned(),
            violations,
        }
    }

    /// Creates a `500 Internal Server Error`.
    pub fn internal(detail: impl Into<String>) -> Self {
        Self::custom(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal Server Error",
            detail,
        )
    }

    /// Returns the HTTP status code.
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    /// Returns the short, human-readable RFC 9457 `title`.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the detailed human-readable RFC 9457 `detail`.
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Returns the RFC 9457 `type` URI reference.
    pub fn error_type(&self) -> &str {
        &self.error_type
    }

    /// Returns any attached constraint violations.
    pub fn violations(&self) -> &[ConstraintViolation] {
        &self.violations
    }

    /// Returns `true` when this error carries validation constraint violations.
    pub fn is_validation(&self) -> bool {
        !self.violations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_error_formats_detail_and_status() {
        let err = ApiError::validation(vec![
            ConstraintViolation::new("title", "must not be empty"),
            ConstraintViolation::new("price", "must be positive"),
        ]);

        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(err.is_validation());
        assert_eq!(
            err.detail(),
            "title: must not be empty\nprice: must be positive"
        );
        assert_eq!(err.error_type(), "/validation_errors/constraint_violation");
    }

    #[test]
    fn custom_error_allows_type_override() {
        let err = ApiError::conflict("duplicate key").with_type("https://example.com/errors/dup");
        assert_eq!(err.status(), StatusCode::CONFLICT);
        assert_eq!(err.error_type(), "https://example.com/errors/dup");
        assert!(!err.is_validation());
    }
}

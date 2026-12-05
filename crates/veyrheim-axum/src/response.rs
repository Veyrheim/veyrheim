//! HTTP response builders emitting strictly formatted JSON-LD / Hydra responses.

use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_LOCATION, CONTENT_TYPE, LOCATION};
use http::{HeaderValue, StatusCode as HttpStatusCode};
use serde_json::Value;
use veyrheim_core::{ApiError, StatusCode};
use veyrheim_jsonld::serialize_error;

const JSONLD_CONTENT_TYPE_VALUE: &str = "application/ld+json; charset=utf-8";

/// Converts a transport-agnostic [`veyrheim_core::StatusCode`] into an [`http::StatusCode`].
pub fn to_http_status(status: StatusCode) -> HttpStatusCode {
    HttpStatusCode::from_u16(status.as_u16()).unwrap_or(HttpStatusCode::INTERNAL_SERVER_ERROR)
}

/// Builds a JSON-LD HTTP response with the given status code and JSON payload.
pub fn jsonld_response(status: StatusCode, body: &Value) -> Response {
    match serde_json::to_vec(body) {
        Ok(bytes) => {
            let mut resp = (to_http_status(status), bytes).into_response();
            resp.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static(JSONLD_CONTENT_TYPE_VALUE),
            );
            resp
        }
        Err(err) => error_response(&ApiError::internal(format!(
            "Failed to encode JSON-LD response: {err}"
        ))),
    }
}

/// Builds a `201 Created` JSON-LD response with `Location` and `Content-Location` headers set to
/// the newly created resource's canonical IRI.
pub fn created_jsonld_response(iri: &str, body: &Value) -> Response {
    let mut resp = jsonld_response(StatusCode::CREATED, body);
    if let Ok(val) = HeaderValue::from_str(iri) {
        resp.headers_mut().insert(LOCATION, val.clone());
        resp.headers_mut().insert(CONTENT_LOCATION, val);
    }
    resp
}

/// Builds an empty `204 No Content` response.
pub fn no_content_response() -> Response {
    HttpStatusCode::NO_CONTENT.into_response()
}

/// Converts an [`ApiError`] into a JSON-LD `hydra:Error` / `ConstraintViolation` HTTP response.
pub fn error_response(error: &ApiError) -> Response {
    let payload = serialize_error(error);
    let bytes = serde_json::to_vec(&payload).unwrap_or_else(|_| {
        format!(
            r#"{{"@type":"hydra:Error","title":"{}","detail":"{}","status":{}}}"#,
            error.title(),
            error.detail(),
            error.status().as_u16()
        )
        .into_bytes()
    });
    let mut resp = (to_http_status(error.status()), bytes).into_response();
    resp.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static(JSONLD_CONTENT_TYPE_VALUE),
    );
    resp
}

/// Wrapper implementing [`IntoResponse`] for [`Result<Response, ApiError>`].
pub fn finish(result: Result<Response, ApiError>) -> Response {
    match result {
        Ok(resp) => resp,
        Err(err) => error_response(&err),
    }
}

/// Ensures the constant stays synced with `veyrheim_jsonld::JSONLD_MEDIA_TYPE`.
#[cfg(test)]
mod tests {
    use veyrheim_jsonld::JSONLD_MEDIA_TYPE;

    use super::*;

    #[test]
    fn jsonld_content_type_matches_canonical_media_type() {
        assert!(JSONLD_CONTENT_TYPE_VALUE.starts_with(JSONLD_MEDIA_TYPE));
    }
}

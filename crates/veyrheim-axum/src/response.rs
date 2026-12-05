//! HTTP response builders emitting strictly formatted JSON-LD / Hydra responses, RFC 8288 Hydra
//! `Link` headers, and RFC 9745 / RFC 8594 `Deprecation` & `Sunset` headers.

use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_LOCATION, CONTENT_TYPE, LINK, LOCATION};
use http::{HeaderName, HeaderValue, StatusCode as HttpStatusCode};
use serde_json::Value;
use veyrheim_core::{ApiError, OperationMetadata, StatusCode};
use veyrheim_jsonld::serialize_error;

const JSONLD_CONTENT_TYPE_VALUE: &str = "application/ld+json; charset=utf-8";
const HEADER_DEPRECATION: HeaderName = HeaderName::from_static("deprecation");
const HEADER_SUNSET: HeaderName = HeaderName::from_static("sunset");

/// Converts a transport-agnostic [`veyrheim_core::StatusCode`] into an [`http::StatusCode`].
pub fn to_http_status(status: StatusCode) -> HttpStatusCode {
    HttpStatusCode::from_u16(status.as_u16()).unwrap_or(HttpStatusCode::INTERNAL_SERVER_ERROR)
}

/// Builds a JSON-LD HTTP response with the given status code and JSON payload.
pub fn jsonld_response(status: StatusCode, body: &Value) -> Response {
    match serde_json::to_vec(body) {
        Ok(bytes) => jsonld_bytes_response(status, bytes),
        Err(err) => error_response(&ApiError::internal(format!(
            "Failed to encode JSON-LD response: {err}"
        ))),
    }
}

/// Builds a JSON-LD HTTP response from pre-encoded UTF-8 JSON bytes.
pub fn jsonld_bytes_response(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut resp = (to_http_status(status), bytes).into_response();
    resp.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static(JSONLD_CONTENT_TYPE_VALUE),
    );
    resp
}

/// Builds a resource creation JSON-LD response with `Location` and `Content-Location` headers set
/// to the newly created resource's canonical IRI.
pub fn created_jsonld_response(status: StatusCode, iri: &str, body: &Value) -> Response {
    let mut resp = jsonld_response(status, body);
    if let Ok(val) = HeaderValue::from_str(iri) {
        resp.headers_mut().insert(LOCATION, val.clone());
        resp.headers_mut().insert(CONTENT_LOCATION, val);
    }
    resp
}

/// Builds an empty HTTP response with the given status code (for example `204 No Content`).
pub fn empty_response(status: StatusCode) -> Response {
    to_http_status(status).into_response()
}

/// Builds an empty `204 No Content` response.
pub fn no_content_response() -> Response {
    empty_response(StatusCode::NO_CONTENT)
}

/// Appends the RFC 8288 Hydra `Link` header (`rel="http://www.w3.org/ns/hydra/core#apiDocumentation"`)
/// when configured.
pub fn apply_hydra_link_header(resp: &mut Response, link_header: Option<&HeaderValue>) {
    if let Some(value) = link_header {
        resp.headers_mut().append(LINK, value.clone());
    }
}

/// Applies operation-level `Deprecation` and `Sunset` HTTP response headers when declared.
pub fn apply_operation_headers(resp: &mut Response, op: &OperationMetadata) {
    if op.deprecated {
        resp.headers_mut()
            .insert(HEADER_DEPRECATION, HeaderValue::from_static("true"));
    }
    if let Some(sunset) = op.sunset
        && let Ok(val) = HeaderValue::from_str(sunset)
    {
        resp.headers_mut().insert(HEADER_SUNSET, val);
    }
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

/// Converts a handler [`Result<Response, ApiError>`] into a final HTTP [`Response`], attaching the
/// Hydra `Link` header on both success and error responses.
pub fn finish(result: Result<Response, ApiError>, link_header: Option<&HeaderValue>) -> Response {
    let mut resp = match result {
        Ok(resp) => resp,
        Err(err) => error_response(&err),
    };
    apply_hydra_link_header(&mut resp, link_header);
    resp
}

/// Finalizes a resource operation handler result, attaching operation-level `Deprecation` /
/// `Sunset` headers on success and the Hydra `Link` header on all responses.
pub fn finish_operation(
    result: Result<Response, ApiError>,
    op: &OperationMetadata,
    link_header: Option<&HeaderValue>,
) -> Response {
    let mut resp = match result {
        Ok(mut resp) => {
            apply_operation_headers(&mut resp, op);
            resp
        }
        Err(err) => error_response(&err),
    };
    apply_hydra_link_header(&mut resp, link_header);
    resp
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

//! HTTP response builders emitting strictly formatted JSON-LD / Hydra responses, RFC 8288 Hydra
//! `Link` headers, RFC 9745 / RFC 8594 `Deprecation` & `Sunset` headers, and RFC 9110 HTTP
//! caching (`ETag`, `Cache-Control`, `Vary`, `Cache-Tags`, `304 Not Modified`).

use axum::response::{IntoResponse, Response};
use http::header::{CONTENT_LOCATION, CONTENT_TYPE, LINK, LOCATION};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode as HttpStatusCode};
use serde_json::Value;
use veyrheim_core::{ApiError, CacheHeadersConfig, OperationMetadata, StatusCode};
use veyrheim_jsonld::serialize_error_with_prefix;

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

/// Builds a JSON-LD HTTP response applying optional RFC 9110 caching headers (`ETag`,
/// `Cache-Control`, `Vary`, `Cache-Tags`, conditional `304 Not Modified`).
pub fn cached_jsonld_response(
    req_headers: &HeaderMap,
    status: StatusCode,
    body: &Value,
    cache_cfg: Option<CacheHeadersConfig>,
) -> Response {
    #[cfg(feature = "cache")]
    if let Some(cfg) = cache_cfg {
        return build_cached_response(req_headers, status, body, &cfg);
    }

    #[cfg(not(feature = "cache"))]
    let _ = (req_headers, cache_cfg);

    jsonld_response(status, body)
}

#[cfg(feature = "cache")]
fn build_cached_response(
    req_headers: &HeaderMap,
    status: StatusCode,
    body: &Value,
    cfg: &CacheHeadersConfig,
) -> Response {
    use http::header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH, VARY};

    let bytes = match serde_json::to_vec(body) {
        Ok(b) => b,
        Err(err) => {
            return error_response(&ApiError::internal(format!(
                "Failed to encode JSON-LD response: {err}"
            )));
        }
    };

    let etag = cfg
        .etag
        .then(|| veyrheim_cache::compute_strong_etag(&bytes));
    let is_not_modified = etag.as_deref().is_some_and(|tag| {
        req_headers
            .get(IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|inm| veyrheim_cache::matches_if_none_match(inm, tag))
    });

    let mut resp = if is_not_modified {
        HttpStatusCode::NOT_MODIFIED.into_response()
    } else {
        jsonld_bytes_response(status, bytes)
    };

    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(&tag)
    {
        resp.headers_mut().insert(ETAG, val);
    }
    if let Some(cc) = veyrheim_cache::format_cache_control(cfg)
        && let Ok(val) = HeaderValue::from_str(&cc)
    {
        resp.headers_mut().insert(CACHE_CONTROL, val);
    }
    if let Some(vary) = veyrheim_cache::format_vary(cfg)
        && let Ok(val) = HeaderValue::from_str(&vary)
    {
        resp.headers_mut().insert(VARY, val);
    }
    let tags = veyrheim_cache::extract_cache_tags(body);
    if let Some(tags_str) = veyrheim_cache::format_cache_tags(&tags)
        && let Ok(val) = HeaderValue::from_str(&tags_str)
    {
        resp.headers_mut().insert(
            HeaderName::from_static(veyrheim_cache::CACHE_TAGS_HEADER),
            val,
        );
    }
    resp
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

/// Appends an RFC 8288 `Link` header when configured.
pub fn apply_link_header(resp: &mut Response, link_header: Option<&HeaderValue>) {
    if let Some(value) = link_header {
        resp.headers_mut().append(LINK, value.clone());
    }
}

/// Appends the RFC 8288 Hydra `Link` header (`rel="http://www.w3.org/ns/hydra/core#apiDocumentation"`)
/// when configured.
pub fn apply_hydra_link_header(resp: &mut Response, link_header: Option<&HeaderValue>) {
    apply_link_header(resp, link_header);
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
    error_response_with_prefix(error, "")
}

/// Converts an [`ApiError`] into a JSON-LD `hydra:Error` / `ConstraintViolation` HTTP response
/// whose `@context` and `@id` are prefixed with `api_prefix` (for example `"/api"`).
pub fn error_response_with_prefix(error: &ApiError, api_prefix: &str) -> Response {
    let payload = serialize_error_with_prefix(error, api_prefix);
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
    finish_with_prefix(result, link_header, "")
}

/// Converts a handler [`Result<Response, ApiError>`] into a final HTTP [`Response`] using
/// `api_prefix` for error `@context` / `@id` IRIs.
pub fn finish_with_prefix(
    result: Result<Response, ApiError>,
    link_header: Option<&HeaderValue>,
    api_prefix: &str,
) -> Response {
    let mut resp = match result {
        Ok(resp) => resp,
        Err(err) => error_response_with_prefix(&err, api_prefix),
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
    finish_operation_with_prefix(result, op, link_header, "")
}

/// Finalizes a resource operation handler result using `api_prefix` for error `@context` / `@id`
/// IRIs.
pub fn finish_operation_with_prefix(
    result: Result<Response, ApiError>,
    op: &OperationMetadata,
    link_header: Option<&HeaderValue>,
    api_prefix: &str,
) -> Response {
    let mut resp = match result {
        Ok(mut resp) => {
            apply_operation_headers(&mut resp, op);
            resp
        }
        Err(err) => error_response_with_prefix(&err, api_prefix),
    };
    apply_hydra_link_header(&mut resp, link_header);
    resp
}

/// Ensures the constant stays synced with `veyrheim_jsonld::JSONLD_MEDIA_TYPE`.
#[cfg(test)]
mod tests {
    use http::header::{CONTENT_LOCATION, CONTENT_TYPE, LINK, LOCATION};
    use serde_json::json;
    use veyrheim_core::{HttpMethod, OperationKind};
    use veyrheim_jsonld::JSONLD_MEDIA_TYPE;

    use super::*;

    const DEPRECATED_OP: OperationMetadata = OperationMetadata {
        name: "legacy_get",
        kind: OperationKind::Get,
        method: HttpMethod::Get,
        uri_template: "/items/{id}",
        status_code: StatusCode::OK,
        summary: None,
        description: None,
        deprecated: true,
        sunset: Some("Wed, 31 Dec 2026 23:59:59 GMT"),
        provider_type: None,
        processor_type: None,
        tag: None,
        deprecation_reason: None,
        normalization_groups: &[],
        denormalization_groups: &[],
        validation_groups: &[],
        security: None,
        security_post_denormalize: None,
        security_message: None,
        has_security_fn: false,
        is_subresource: false,
        uri_variables: &[],
        cache_headers: None,
        messenger: false,
    };

    #[test]
    fn jsonld_content_type_matches_canonical_media_type() {
        assert!(JSONLD_CONTENT_TYPE_VALUE.starts_with(JSONLD_MEDIA_TYPE));
    }

    #[test]
    fn no_content_and_created_responses_set_expected_status_and_headers() {
        let empty = no_content_response();
        assert_eq!(empty.status(), HttpStatusCode::NO_CONTENT);

        let created = created_jsonld_response(
            StatusCode::CREATED,
            "/books/42",
            &json!({"@id": "/books/42"}),
        );
        assert_eq!(created.status(), HttpStatusCode::CREATED);
        assert_eq!(
            created
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("/books/42")
        );
        assert_eq!(
            created
                .headers()
                .get(CONTENT_LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("/books/42")
        );
        assert_eq!(
            created
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(JSONLD_CONTENT_TYPE_VALUE)
        );
    }

    #[test]
    fn finish_and_finish_operation_apply_link_and_deprecation_headers() {
        let link = HeaderValue::from_static(
            r#"</docs.jsonld>; rel="http://www.w3.org/ns/hydra/core#apiDocumentation""#,
        );

        let ok_resp = finish(Ok(empty_response(StatusCode::NO_CONTENT)), Some(&link));
        assert_eq!(ok_resp.status(), HttpStatusCode::NO_CONTENT);
        assert_eq!(ok_resp.headers().get(LINK), Some(&link));

        let err_resp = finish(Err(ApiError::not_found("missing")), Some(&link));
        assert_eq!(err_resp.status(), HttpStatusCode::NOT_FOUND);
        assert_eq!(err_resp.headers().get(LINK), Some(&link));
        assert_eq!(
            err_resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(JSONLD_CONTENT_TYPE_VALUE)
        );

        let dep_resp = finish_operation(
            Ok(jsonld_response(StatusCode::OK, &json!({"ok": true}))),
            &DEPRECATED_OP,
            Some(&link),
        );
        assert_eq!(
            dep_resp
                .headers()
                .get(&HEADER_DEPRECATION)
                .and_then(|v| v.to_str().ok()),
            Some("true")
        );
        assert_eq!(
            dep_resp
                .headers()
                .get(&HEADER_SUNSET)
                .and_then(|v| v.to_str().ok()),
            Some("Wed, 31 Dec 2026 23:59:59 GMT")
        );
        assert_eq!(dep_resp.headers().get(LINK), Some(&link));

        let dep_err = finish_operation(Err(ApiError::forbidden("denied")), &DEPRECATED_OP, None);
        assert_eq!(dep_err.status(), HttpStatusCode::FORBIDDEN);
        assert!(dep_err.headers().get(&HEADER_DEPRECATION).is_none());
        assert!(dep_err.headers().get(LINK).is_none());
    }

    #[test]
    fn cached_jsonld_response_without_config_returns_plain_jsonld() {
        let resp = cached_jsonld_response(
            &HeaderMap::new(),
            StatusCode::OK,
            &json!({"@id": "/books/1"}),
            None,
        );
        assert_eq!(resp.status(), HttpStatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(JSONLD_CONTENT_TYPE_VALUE)
        );
    }

    #[cfg(feature = "cache")]
    #[test]
    fn cached_jsonld_response_emits_etag_and_handles_if_none_match() {
        use http::header::{CACHE_CONTROL, ETAG, IF_NONE_MATCH};

        let cfg = CacheHeadersConfig {
            etag: true,
            max_age: Some(60),
            public: Some(true),
            ..CacheHeadersConfig::default()
        };
        let body = json!({"@id": "/books/1", "title": "Dune"});
        let first = cached_jsonld_response(&HeaderMap::new(), StatusCode::OK, &body, Some(cfg));
        assert_eq!(first.status(), HttpStatusCode::OK);
        let etag = first
            .headers()
            .get(ETAG)
            .expect("ETag header")
            .to_str()
            .expect("valid etag")
            .to_owned();
        assert!(first.headers().get(CACHE_CONTROL).is_some());

        let mut req_headers = HeaderMap::new();
        req_headers.insert(IF_NONE_MATCH, HeaderValue::from_str(&etag).expect("etag"));
        let second = cached_jsonld_response(&req_headers, StatusCode::OK, &body, Some(cfg));
        assert_eq!(second.status(), HttpStatusCode::NOT_MODIFIED);
        assert_eq!(
            second.headers().get(ETAG).and_then(|v| v.to_str().ok()),
            Some(etag.as_str())
        );
    }
}

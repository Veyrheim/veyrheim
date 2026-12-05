//! In-process HTTP test client wrapping an `axum::Router` or `veyrheim_axum::BuiltApp`.

use axum::Router;
use axum::body::Body;
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, LINK};
use http::{HeaderMap, Method, Request, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tower::ServiceExt;
use veyrheim_axum::BuiltApp;
use veyrheim_core::ApiResource;
use veyrheim_jsonld::{HYDRA_API_DOCS_LINK_REL, JSONLD_MEDIA_TYPE, MERGE_PATCH_MEDIA_TYPE};

use crate::assertions::{
    assert_constraint_violation, assert_hydra_collection, assert_hydra_error, assert_hydra_view,
    assert_json_contains, assert_matches_collection_schema, assert_matches_resource_schema,
};

/// In-process JSON-LD / Hydra test client wrapping an [`axum::Router`].
///
/// Sends `Accept: application/ld+json` by default, `Content-Type: application/ld+json` on
/// `POST`/`PUT`, and `Content-Type: application/merge-patch+json` on `PATCH`.
#[derive(Clone)]
pub struct TestClient {
    router: Router,
    bearer_token: Option<String>,
    default_headers: Vec<(String, String)>,
}

impl TestClient {
    /// Creates a [`TestClient`] targeting `router`.
    pub fn new(router: Router) -> Self {
        Self {
            router,
            bearer_token: None,
            default_headers: Vec::new(),
        }
    }

    /// Creates a [`TestClient`] directly from a [`BuiltApp`].
    pub fn from_app(app: BuiltApp) -> Self {
        Self::new(app.into_router())
    }

    /// Returns a cloned client that attaches `Authorization: Bearer <token>` on every request.
    #[must_use]
    pub fn with_bearer_token(&self, token: impl Into<String>) -> Self {
        Self {
            router: self.router.clone(),
            bearer_token: Some(token.into()),
            default_headers: self.default_headers.clone(),
        }
    }

    /// Returns a cloned client that attaches an additional default header on every request.
    #[must_use]
    pub fn with_header(&self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let mut headers = self.default_headers.clone();
        headers.push((name.into(), value.into()));
        Self {
            router: self.router.clone(),
            bearer_token: self.bearer_token.clone(),
            default_headers: headers,
        }
    }

    /// Returns a cloned anonymous client with no `Authorization` header.
    #[must_use]
    pub fn anonymous(&self) -> Self {
        Self {
            router: self.router.clone(),
            bearer_token: None,
            default_headers: self.default_headers.clone(),
        }
    }

    /// Sends a `GET` request with `Accept: application/ld+json`.
    pub async fn get(&self, uri: &str) -> TestResponse {
        self.send(Method::GET, uri, None, &[], None).await
    }

    /// Sends a `GET` request with extra custom HTTP headers.
    pub async fn get_with_headers(
        &self,
        uri: &str,
        extra_headers: &[(&str, &str)],
    ) -> TestResponse {
        self.send(Method::GET, uri, None, extra_headers, None).await
    }

    /// Sends a `POST` request serialized as `application/ld+json`.
    ///
    /// # Panics
    ///
    /// Panics if `body` fails to serialize to JSON.
    pub async fn post<T: Serialize>(&self, uri: &str, body: &T) -> TestResponse {
        let bytes = serde_json::to_vec(body).expect("serialize POST body");
        self.send(Method::POST, uri, Some(JSONLD_MEDIA_TYPE), &[], Some(bytes))
            .await
    }

    /// Sends a `PUT` request serialized as `application/ld+json`.
    ///
    /// # Panics
    ///
    /// Panics if `body` fails to serialize to JSON.
    pub async fn put<T: Serialize>(&self, uri: &str, body: &T) -> TestResponse {
        let bytes = serde_json::to_vec(body).expect("serialize PUT body");
        self.send(Method::PUT, uri, Some(JSONLD_MEDIA_TYPE), &[], Some(bytes))
            .await
    }

    /// Sends a `PATCH` request serialized as `application/merge-patch+json`.
    ///
    /// # Panics
    ///
    /// Panics if `body` fails to serialize to JSON.
    pub async fn patch<T: Serialize>(&self, uri: &str, body: &T) -> TestResponse {
        let bytes = serde_json::to_vec(body).expect("serialize PATCH body");
        self.send(
            Method::PATCH,
            uri,
            Some(MERGE_PATCH_MEDIA_TYPE),
            &[],
            Some(bytes),
        )
        .await
    }

    /// Sends a `DELETE` request.
    pub async fn delete(&self, uri: &str) -> TestResponse {
        self.send(Method::DELETE, uri, None, &[], None).await
    }

    /// Sends an arbitrary HTTP request with custom method, headers, and optional raw body bytes.
    ///
    /// # Panics
    ///
    /// Panics if the HTTP request cannot be constructed or reading the response body fails.
    pub async fn send(
        &self,
        method: Method,
        uri: &str,
        content_type: Option<&str>,
        extra_headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);

        let has_explicit_accept = extra_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("accept"))
            || self
                .default_headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("accept"));
        if !has_explicit_accept {
            builder = builder.header(ACCEPT, JSONLD_MEDIA_TYPE);
        }
        if let Some(ct) = content_type {
            builder = builder.header(CONTENT_TYPE, ct);
        }
        if let Some(tok) = &self.bearer_token {
            builder = builder.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        for (name, value) in &self.default_headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        for (name, value) in extra_headers {
            builder = builder.header(*name, *value);
        }

        let req = builder
            .body(body.map_or_else(Body::empty, Body::from))
            .expect("valid test request");
        let resp = self
            .router
            .clone()
            .oneshot(req)
            .await
            .expect("in-process router call");

        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("read test response body")
            .to_vec();

        TestResponse {
            status,
            headers,
            bytes,
        }
    }
}

/// Captured HTTP response returned by [`TestClient`] with chainable JSON-LD & Hydra assertions.
#[derive(Debug, Clone)]
pub struct TestResponse {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl TestResponse {
    /// Returns the HTTP status code.
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    /// Returns all response headers.
    pub const fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    /// Returns the first header value for `name` as UTF-8, if present.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    /// Returns the raw response body bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns the response body decoded as UTF-8 text.
    ///
    /// # Panics
    ///
    /// Panics if the body is not valid UTF-8.
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).expect("response body must be valid UTF-8")
    }

    /// Parses the response body as [`serde_json::Value`].
    ///
    /// # Panics
    ///
    /// Panics if the body is not valid JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or_else(|err| {
            panic!(
                "response body is not valid JSON ({err}): {}",
                String::from_utf8_lossy(&self.bytes)
            )
        })
    }

    /// Deserializes the response body into `T`.
    ///
    /// # Panics
    ///
    /// Panics if deserialization fails.
    pub fn json_as<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.bytes).expect("deserialize response body")
    }

    /// Asserts the response has status `expected`.
    ///
    /// # Panics
    ///
    /// Panics with status and body details if the status does not match.
    pub fn assert_status(&self, expected: StatusCode) -> &Self {
        assert_eq!(
            self.status,
            expected,
            "expected HTTP {expected}, got {} with body: {}",
            self.status,
            String::from_utf8_lossy(&self.bytes)
        );
        self
    }

    /// Asserts `200 OK`.
    pub fn assert_ok(&self) -> &Self {
        self.assert_status(StatusCode::OK)
    }

    /// Asserts `201 Created`.
    pub fn assert_created(&self) -> &Self {
        self.assert_status(StatusCode::CREATED)
    }

    /// Asserts `202 Accepted`.
    pub fn assert_accepted(&self) -> &Self {
        self.assert_status(StatusCode::ACCEPTED)
    }

    /// Asserts `204 No Content`.
    pub fn assert_no_content(&self) -> &Self {
        self.assert_status(StatusCode::NO_CONTENT)
    }

    /// Asserts `304 Not Modified`.
    pub fn assert_not_modified(&self) -> &Self {
        self.assert_status(StatusCode::NOT_MODIFIED)
    }

    /// Asserts `400 Bad Request`.
    pub fn assert_bad_request(&self) -> &Self {
        self.assert_status(StatusCode::BAD_REQUEST)
    }

    /// Asserts `401 Unauthorized`.
    pub fn assert_unauthorized(&self) -> &Self {
        self.assert_status(StatusCode::UNAUTHORIZED)
    }

    /// Asserts `403 Forbidden`.
    pub fn assert_forbidden(&self) -> &Self {
        self.assert_status(StatusCode::FORBIDDEN)
    }

    /// Asserts `404 Not Found`.
    pub fn assert_not_found(&self) -> &Self {
        self.assert_status(StatusCode::NOT_FOUND)
    }

    /// Asserts `406 Not Acceptable`.
    pub fn assert_not_acceptable(&self) -> &Self {
        self.assert_status(StatusCode::NOT_ACCEPTABLE)
    }

    /// Asserts `415 Unsupported Media Type`.
    pub fn assert_unsupported_media_type(&self) -> &Self {
        self.assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE)
    }

    /// Asserts `422 Unprocessable Entity`.
    pub fn assert_unprocessable_entity(&self) -> &Self {
        self.assert_status(StatusCode::UNPROCESSABLE_ENTITY)
    }

    /// Asserts header `name` exists and equals `expected`.
    ///
    /// # Panics
    ///
    /// Panics if the header is missing or has a different value.
    pub fn assert_header(&self, name: &str, expected: &str) -> &Self {
        let actual = self
            .header(name)
            .unwrap_or_else(|| panic!("expected response header `{name}` to be `{expected}`"));
        assert_eq!(
            actual, expected,
            "unexpected header `{name}` value: got `{actual}`, expected `{expected}`"
        );
        self
    }

    /// Asserts header `name` is present and returns its value.
    ///
    /// # Panics
    ///
    /// Panics if the header is missing or not valid UTF-8.
    pub fn assert_header_exists(&self, name: &str) -> &str {
        self.header(name)
            .unwrap_or_else(|| panic!("expected response header `{name}` to be present"))
    }

    /// Asserts an `ETag` header is present and returns its value.
    ///
    /// # Panics
    ///
    /// Panics if the `ETag` header is missing.
    pub fn assert_etag(&self) -> &str {
        self.assert_header_exists("etag")
    }

    /// Asserts the `Content-Type` header starts with `application/ld+json`.
    ///
    /// # Panics
    ///
    /// Panics if missing or not `application/ld+json`.
    pub fn assert_jsonld_content_type(&self) -> &Self {
        let ct = self
            .header("content-type")
            .expect("missing Content-Type header");
        assert!(
            ct.starts_with(JSONLD_MEDIA_TYPE),
            "expected Content-Type `{JSONLD_MEDIA_TYPE}`, got `{ct}`"
        );
        self
    }

    /// Asserts the RFC 8288 Hydra `Link` header points to `docs_path` (e.g. `"/docs.jsonld"`).
    ///
    /// # Panics
    ///
    /// Panics if no `Link` header matches.
    pub fn assert_hydra_link_header(&self, docs_path: &str) -> &Self {
        let expected = format!("<{docs_path}>; rel=\"{HYDRA_API_DOCS_LINK_REL}\"");
        let found = self
            .headers
            .get_all(LINK)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v == expected);
        assert!(
            found,
            "expected Link header `{expected}` in {:?}",
            self.headers
        );
        self
    }

    /// Asserts the JSON response body recursively contains `subset`.
    pub fn assert_json_contains(&self, subset: &Value) -> &Self {
        assert_json_contains(&self.json(), subset);
        self
    }

    /// Asserts the JSON-LD item body validates against `R`'s JSON Schema Draft 2020-12.
    pub fn assert_matches_resource_schema<R: ApiResource>(&self) -> &Self {
        assert_matches_resource_schema::<R>(&self.json());
        self
    }

    /// Asserts the `hydra:Collection` body validates against `R`'s collection JSON Schema Draft
    /// 2020-12.
    pub fn assert_matches_collection_schema<R: ApiResource>(&self) -> &Self {
        assert_matches_collection_schema::<R>(&self.json());
        self
    }

    /// Asserts `hydra:Collection` type, member count, and optional `hydra:totalItems`.
    pub fn assert_hydra_collection(
        &self,
        expected_total: Option<u64>,
        expected_member_count: usize,
    ) -> &Self {
        assert_hydra_collection(&self.json(), expected_total, expected_member_count);
        self
    }

    /// Asserts the `hydra:view` (`hydra:PartialCollectionView`) contains `expected_subset`.
    pub fn assert_hydra_view(&self, expected_subset: &Value) -> &Self {
        assert_hydra_view(&self.json(), expected_subset);
        self
    }

    /// Asserts the response is a JSON-LD `hydra:Error` matching `expected_status`.
    ///
    /// # Panics
    ///
    /// Panics if the HTTP status code or JSON-LD error body does not match `expected_status`.
    pub fn assert_hydra_error(&self, expected_status: u16) -> &Self {
        assert_eq!(self.status.as_u16(), expected_status);
        assert_hydra_error(&self.json(), expected_status);
        self
    }

    /// Asserts the response is a `422` `ConstraintViolation` containing `property_path`.
    pub fn assert_constraint_violation(&self, property_path: &str) -> &Self {
        self.assert_unprocessable_entity();
        assert_constraint_violation(&self.json(), property_path);
        self
    }
}

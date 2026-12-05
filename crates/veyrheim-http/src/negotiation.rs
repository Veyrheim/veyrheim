//! Strict JSON-LD / Hydra content negotiation (`Accept` → `406`, `Content-Type` → `415`).
//!
//! Implements ADR 0002: strict JSON-LD by default with an opt-in `application/json` media-type
//! alias that still emits and consumes JSON-LD payloads.

use http::HeaderMap;
use http::header::{ACCEPT, CONTENT_TYPE};
use veyrheim_core::ApiError;
use veyrheim_jsonld::{JSONLD_MEDIA_TYPE, MERGE_PATCH_MEDIA_TYPE};

/// Content negotiation settings for a Veyrheim HTTP application.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NegotiationConfig {
    /// When `true`, accepts `application/json` as a compatibility alias for `application/ld+json`
    /// on `Accept` headers and `POST`/`PUT` `Content-Type` headers. Responses are still emitted
    /// with `Content-Type: application/ld+json; charset=utf-8` and `PATCH` still requires
    /// `application/merge-patch+json`.
    pub allow_json_media_type_alias: bool,
}

/// Expected request body media type for write operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedContentType {
    /// `application/ld+json` (used for `POST` and `PUT`).
    JsonLd,
    /// `application/merge-patch+json` (used for `PATCH`, RFC 7396).
    MergePatch,
}

/// Validates the request's `Accept` header against JSON-LD support.
///
/// # Errors
///
/// Returns `406 Not Acceptable` if the client explicitly rejects `application/ld+json` or only
/// accepts unsupported formats.
pub fn check_accept(headers: &HeaderMap, config: NegotiationConfig) -> Result<(), ApiError> {
    let Some(raw) = headers.get(ACCEPT) else {
        return Ok(());
    };
    let Ok(header_str) = raw.to_str() else {
        return Err(ApiError::not_acceptable(
            "Invalid non-ASCII `Accept` header; only `application/ld+json` is supported.",
        ));
    };
    let trimmed = header_str.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    // Track highest-specificity match per RFC 9110: exact > type/* > */*.
    let mut exact_q: Option<f32> = None;
    let mut alias_q: Option<f32> = None;
    let mut app_wildcard_q: Option<f32> = None;
    let mut any_wildcard_q: Option<f32> = None;

    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut segments = part.split(';');
        let media_range = segments.next().unwrap_or("").trim().to_ascii_lowercase();
        let q = parse_quality(segments)?;

        if media_range == JSONLD_MEDIA_TYPE {
            exact_q = Some(exact_q.map_or(q, |prev| prev.max(q)));
        } else if config.allow_json_media_type_alias && media_range == "application/json" {
            alias_q = Some(alias_q.map_or(q, |prev| prev.max(q)));
        } else if media_range == "application/*" {
            app_wildcard_q = Some(app_wildcard_q.map_or(q, |prev| prev.max(q)));
        } else if media_range == "*/*" {
            any_wildcard_q = Some(any_wildcard_q.map_or(q, |prev| prev.max(q)));
        }
    }

    let chosen_q = exact_q
        .or(alias_q)
        .or(app_wildcard_q)
        .or(any_wildcard_q)
        .unwrap_or(0.0);

    if chosen_q > 0.0 {
        Ok(())
    } else {
        Err(ApiError::not_acceptable(format!(
            "Unsupported `Accept` header `{trimmed}`; only `{JSONLD_MEDIA_TYPE}` is supported."
        )))
    }
}

/// Validates the request's `Content-Type` header for operations carrying a body.
///
/// # Errors
///
/// Returns `415 Unsupported Media Type` if `Content-Type` is missing or does not match the
/// expected media type.
pub fn check_content_type(
    headers: &HeaderMap,
    expected: ExpectedContentType,
    config: NegotiationConfig,
) -> Result<(), ApiError> {
    let expected_str = match expected {
        ExpectedContentType::JsonLd => JSONLD_MEDIA_TYPE,
        ExpectedContentType::MergePatch => MERGE_PATCH_MEDIA_TYPE,
    };

    let Some(raw) = headers.get(CONTENT_TYPE) else {
        return Err(ApiError::unsupported_media_type(format!(
            "Missing `Content-Type` header; expected `{expected_str}`."
        )));
    };
    let Ok(header_str) = raw.to_str() else {
        return Err(ApiError::unsupported_media_type(format!(
            "Invalid `Content-Type` header; expected `{expected_str}`."
        )));
    };

    let essence = header_str
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let accepted = match expected {
        ExpectedContentType::JsonLd => {
            essence == JSONLD_MEDIA_TYPE
                || (config.allow_json_media_type_alias && essence == "application/json")
        }
        ExpectedContentType::MergePatch => essence == MERGE_PATCH_MEDIA_TYPE,
    };

    if accepted {
        Ok(())
    } else {
        Err(ApiError::unsupported_media_type(format!(
            "Unsupported `Content-Type` `{essence}`; expected `{expected_str}`."
        )))
    }
}

fn parse_quality<'a>(params: impl Iterator<Item = &'a str>) -> Result<f32, ApiError> {
    for param in params {
        let param = param.trim();
        if let Some((key, val)) = param.split_once('=')
            && key.trim().eq_ignore_ascii_case("q")
        {
            let parsed = val.trim().parse::<f32>().map_err(|_| {
                ApiError::not_acceptable(format!(
                    "Invalid quality value `q={}` in `Accept`.",
                    val.trim()
                ))
            })?;
            if !(0.0..=1.0).contains(&parsed) || parsed.is_nan() {
                return Err(ApiError::not_acceptable(format!(
                    "Quality value `q={parsed}` in `Accept` must be between 0.0 and 1.0."
                )));
            }
            return Ok(parsed);
        }
    }
    Ok(1.0)
}

#[cfg(test)]
mod tests {
    use http::HeaderValue;
    use veyrheim_core::StatusCode;

    use super::*;

    fn headers_with(name: http::HeaderName, value: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert(name, HeaderValue::from_str(value).expect("valid header"));
        map
    }

    #[test]
    fn strict_accept_allows_jsonld_and_wildcards_and_rejects_plain_json() {
        let strict = NegotiationConfig::default();
        assert!(check_accept(&HeaderMap::new(), strict).is_ok());
        assert!(check_accept(&headers_with(ACCEPT, "application/ld+json"), strict).is_ok());
        assert!(
            check_accept(
                &headers_with(ACCEPT, "text/html, application/ld+json;q=0.9"),
                strict
            )
            .is_ok()
        );
        assert!(check_accept(&headers_with(ACCEPT, "*/*"), strict).is_ok());
        assert!(check_accept(&headers_with(ACCEPT, "application/*"), strict).is_ok());

        let err = check_accept(&headers_with(ACCEPT, "application/json"), strict)
            .expect_err("plain json rejected in strict mode");
        assert_eq!(err.status(), StatusCode::NOT_ACCEPTABLE);

        let err = check_accept(&headers_with(ACCEPT, "application/xml"), strict)
            .expect_err("xml rejected");
        assert_eq!(err.status(), StatusCode::NOT_ACCEPTABLE);

        let err = check_accept(
            &headers_with(ACCEPT, "application/ld+json;q=0, */*;q=0.5"),
            strict,
        )
        .expect_err("explicit q=0 rejects json-ld");
        assert_eq!(err.status(), StatusCode::NOT_ACCEPTABLE);
    }

    #[test]
    fn alias_mode_accepts_application_json_for_accept_and_post_but_not_patch() {
        let alias = NegotiationConfig {
            allow_json_media_type_alias: true,
        };
        assert!(check_accept(&headers_with(ACCEPT, "application/json"), alias).is_ok());
        assert!(
            check_content_type(
                &headers_with(CONTENT_TYPE, "application/json; charset=utf-8"),
                ExpectedContentType::JsonLd,
                alias,
            )
            .is_ok()
        );

        let err = check_content_type(
            &headers_with(CONTENT_TYPE, "application/json"),
            ExpectedContentType::MergePatch,
            alias,
        )
        .expect_err("PATCH always requires merge-patch+json");
        assert_eq!(err.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
}

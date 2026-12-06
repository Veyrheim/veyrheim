//! RFC 9110 HTTP caching header builders (`ETag`, `Cache-Control`, `Vary`, `Last-Modified`,
//! `Cache-Tags`) and conditional request evaluators (`If-None-Match`, `If-Modified-Since`).

use std::collections::BTreeSet;

use crate::core::CacheHeadersConfig;
use chrono::{DateTime, Timelike, Utc};
use serde_json::Value;

use crate::cache::sha256::sha256_hex;

/// Default HTTP response header carrying comma-separated canonical IRI cache tags (compatible with
/// Varnish / Souin / CDN surrogate-key purging).
pub const CACHE_TAGS_HEADER: &str = "cache-tags";

/// Computes an RFC 9110 strong `ETag` (`"<sha256-hex>"`) from serialized response body bytes.
///
/// # Examples
///
/// ```
/// let etag = veyrheim::cache::compute_strong_etag(br#"{"@id":"/books/1"}"#);
/// assert!(etag.starts_with('"') && etag.ends_with('"'));
/// ```
pub fn compute_strong_etag(bytes: &[u8]) -> String {
    format!("\"{}\"", sha256_hex(bytes))
}

/// Computes an RFC 9110 weak `ETag` (`W/"<sha256-hex>"`) from serialized response body bytes.
pub fn compute_weak_etag(bytes: &[u8]) -> String {
    format!("W/\"{}\"", sha256_hex(bytes))
}

/// Evaluates an HTTP `If-None-Match` header against `current_etag` using RFC 9110 §13.1.2 weak
/// comparison.
///
/// # Examples
///
/// ```
/// use veyrheim::cache::{compute_strong_etag, matches_if_none_match};
///
/// let etag = compute_strong_etag(b"hello");
/// assert!(matches_if_none_match(&etag, &etag));
/// assert!(matches_if_none_match(&format!("W/{etag}"), &etag));
/// assert!(matches_if_none_match("*", &etag));
/// assert!(!matches_if_none_match("\"other\"", &etag));
/// ```
pub fn matches_if_none_match(if_none_match: &str, current_etag: &str) -> bool {
    let trimmed = if_none_match.trim();
    if trimmed == "*" {
        return true;
    }
    let normalized_current = strip_weak_prefix(current_etag.trim());
    trimmed
        .split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || strip_weak_prefix(candidate) == normalized_current)
}

fn strip_weak_prefix(tag: &str) -> &str {
    tag.strip_prefix("W/")
        .or_else(|| tag.strip_prefix("w/"))
        .unwrap_or(tag)
}

/// Formats `timestamp` as an RFC 9110 IMF-fixdate (`"Sat, 05 Dec 2026 12:00:00 GMT"`) suitable for
/// the `Last-Modified` header.
///
/// # Examples
///
/// ```
/// use chrono::{TimeZone, Utc};
///
/// let dt = Utc.with_ymd_and_hms(2026, 12, 5, 12, 0, 0).unwrap();
/// assert_eq!(
///     veyrheim::cache::format_http_date(dt),
///     "Sat, 05 Dec 2026 12:00:00 GMT"
/// );
/// ```
pub fn format_http_date(timestamp: DateTime<Utc>) -> String {
    timestamp.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// Evaluates an HTTP `If-Modified-Since` header against `last_modified` (truncated to whole
/// seconds per RFC 9110 §13.1.3), returning `true` when the representation is NOT modified (`304`).
pub fn is_not_modified_since(if_modified_since: &str, last_modified: DateTime<Utc>) -> bool {
    let Ok(parsed) = DateTime::parse_from_rfc2822(if_modified_since.trim()) else {
        return false;
    };
    let since_utc = parsed.with_timezone(&Utc);
    let last_sec = last_modified.with_nanosecond(0).unwrap_or(last_modified);
    last_sec <= since_utc
}

/// Formats a `Cache-Control` header value from [`CacheHeadersConfig`], or returns `None` when no
/// `Cache-Control` directives are configured.
///
/// # Examples
///
/// ```
/// use veyrheim::core::CacheHeadersConfig;
///
/// let cfg = CacheHeadersConfig {
///     max_age: Some(60),
///     shared_max_age: Some(120),
///     stale_while_revalidate: Some(30),
///     public: Some(true),
///     ..CacheHeadersConfig::DEFAULT
/// };
/// assert_eq!(
///     veyrheim::cache::format_cache_control(&cfg).as_deref(),
///     Some("public, max-age=60, s-maxage=120, stale-while-revalidate=30")
/// );
/// ```
pub fn format_cache_control(cfg: &CacheHeadersConfig) -> Option<String> {
    let mut parts = Vec::new();
    match cfg.public {
        Some(true) => parts.push("public".to_owned()),
        Some(false) => parts.push("private".to_owned()),
        None => {}
    }
    if let Some(max_age) = cfg.max_age {
        parts.push(format!("max-age={max_age}"));
    }
    if let Some(s_maxage) = cfg.shared_max_age {
        parts.push(format!("s-maxage={s_maxage}"));
    }
    if let Some(swr) = cfg.stale_while_revalidate {
        parts.push(format!("stale-while-revalidate={swr}"));
    }
    if let Some(sie) = cfg.stale_if_error {
        parts.push(format!("stale-if-error={sie}"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

/// Formats a `Vary` header value from [`CacheHeadersConfig`], or returns `None` when empty.
pub fn format_vary(cfg: &CacheHeadersConfig) -> Option<String> {
    if cfg.vary.is_empty() {
        None
    } else {
        Some(cfg.vary.join(", "))
    }
}

/// Extracts all canonical resource IRI cache tags from a serialized JSON-LD payload (`@id` of the
/// top-level resource or collection, all `hydra:member` `@id`s, and referenced IRI relation
/// strings), excluding metadata routes such as `/contexts/*` and `/docs*`.
pub fn extract_cache_tags(jsonld_body: &Value) -> Vec<String> {
    let mut tags = BTreeSet::new();
    collect_iris(jsonld_body, &mut tags);
    tags.into_iter().collect()
}

/// Formats cache tags as a comma-separated `Cache-Tags` header value.
pub fn format_cache_tags(tags: &[String]) -> Option<String> {
    if tags.is_empty() {
        None
    } else {
        Some(tags.join(","))
    }
}

fn collect_iris(value: &Value, tags: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if k == "@context" || k == "hydra:view" || k == "hydra:search" {
                    continue;
                }
                if k == "@id" {
                    if let Value::String(iri) = v {
                        let base_iri = iri.split('?').next().unwrap_or(iri);
                        if is_cacheable_iri(base_iri) {
                            tags.insert(base_iri.to_owned());
                        }
                    }
                } else if let Value::String(s) = v {
                    if is_relation_iri(s) {
                        tags.insert(s.clone());
                    }
                } else {
                    collect_iris(v, tags);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_iris(item, tags);
            }
        }
        _ => {}
    }
}

fn is_cacheable_iri(iri: &str) -> bool {
    iri.starts_with('/')
        && iri.len() > 1
        && !iri.starts_with("/contexts/")
        && !iri.contains("/contexts/")
        && !iri.starts_with("/docs")
        && !iri.ends_with("/docs.jsonld")
        && !iri.ends_with("/docs.json")
        && !iri.starts_with("/schemas/")
        && !iri.contains("/schemas/")
}

fn is_relation_iri(value: &str) -> bool {
    // Matches relative canonical item IRIs like `/authors/019501a0-...` (at least two segments,
    // no whitespace, excluding `/contexts/...` or `/docs...`).
    if !is_cacheable_iri(value) || value.contains(char::is_whitespace) || value.contains('?') {
        return false;
    }
    value.trim_start_matches('/').contains('/')
}

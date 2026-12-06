# ADR 0006: HTTP Caching and IRI Cache Invalidation Architecture

- **Status:** Accepted
- **Date:** 2026-12-05

## Context

Veyrheim provides production HTTP caching and IRI-based invalidation (`veyrheim-cache`) without coupling resources or persistence processors to caching proxies:

- Emitting `ETag`, `Cache-Control`, `Vary`, `Last-Modified`, and `Cache-Tags` on `GET` responses, plus conditional `If-None-Match` (`304 Not Modified`) handling.
- Extracting canonical IRIs from JSON-LD payloads and purging reverse proxies (such as Varnish or Souin) or in-memory caches after writes and deletes.

## Decisions

### 1. HTTP Caching and IRI-Based Invalidation (`veyrheim-cache`)

- `veyrheim-core` defines `CacheHeadersConfig` (`max_age`, `shared_max_age`, `stale_while_revalidate`, `stale_if_error`, `public`, `vary`, `etag`), declarable globally via `App::default_cache_headers(...)`, per resource via `#[api(cache(...))]`, or per operation via `get(..., cache(...))`.
- `veyrheim-cache` implements:
  - Strong RFC 9110 SHA-256 `ETag` hashing (pure Rust with zero `unsafe`) and `If-None-Match` comparison returning `304 Not Modified` with an empty body when unchanged.
  - `Cache-Control`, `Vary`, `Last-Modified` / `If-Modified-Since`, and `Cache-Tags` formatting.
  - `extract_cache_tags(body)`: walks JSON-LD item/collection payloads to collect canonical `@id` and related IRI strings (excluding `@context` and pagination `hydra:view` IRIs).
  - `CachePurger` trait with two implementations:
    - `VarnishBanPurger`: issues HTTP `BAN` requests carrying `Veyrheim-Ban-Regex` (or a configurable header) against Varnish / Souin proxies via `reqwest`.
    - `InMemoryCachePurger`: records purge batches and evicts tagged entries in memory for tests and single-node apps.
  - `InvalidatingProcessorDecorator` / `ErasedInvalidatingDecorator`: automatically registered on `POST`, `PUT`, `PATCH`, and `DELETE` when `App::cache_purger(...)` is configured.

## Consequences

- Resources remain pure API contracts; neither persistence code nor domain DTOs depend on cache proxies.
- As updated in [ADR 0009](0009-workspace-crate-consolidation.md), HTTP caching now lives in `veyrheim::cache` behind two opt-in Cargo features: `cache` (pure Rust, zero `reqwest`) for RFC 9110 headers and `InMemoryCachePurger`, and `varnish` (implies `cache`, pulls `reqwest`) for `VarnishBanPurger`.
- Real HTTP tests validate Varnish `BAN` invalidation against an in-process mock proxy without external Docker services in CI.

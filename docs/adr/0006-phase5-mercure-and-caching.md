# ADR 0006 — Phase 5 Real-Time Mercure Publishing & HTTP Caching Architecture

- **Status:** Accepted
- **Date:** 2026-12-05
- **Phase:** Phase 5 (Real-Time & Caching)

## Context

Phase 5 adds two production HTTP capabilities inspired by API Platform:

1. **Real-time JSON-LD publishing via the Mercure protocol** (`veyrheim-mercure`):
   - Emitting RFC 8288 discovery `Link: <hub_url>; rel="mercure"` headers alongside the Hydra `Link` header.
   - Publishing canonical JSON-LD updates on create (`POST`), update (`PUT`/`PATCH`), and delete (`DELETE`) without coupling resources or persistence processors to Mercure.
2. **HTTP caching & IRI-based invalidation** (`veyrheim-cache`):
   - Standard RFC 9110 caching headers (`ETag`, `Cache-Control`, `Vary`, `Last-Modified`) and conditional `304 Not Modified` handling via `If-None-Match`.
   - Automatic `Cache-Tags` emission containing canonical resource IRIs and pluggable IRI-based cache purging (`CachePurger`, including Varnish/Souin `BAN` and in-memory purgers).

## Decisions

### 1. Mercure as a Composable `Processor` Decorator (`veyrheim-mercure`)

- `veyrheim-mercure` defines a pluggable `MercurePublisher` trait (`HttpMercurePublisher` using `reqwest` + optional HS256 JWT signing via `jsonwebtoken`, plus `InMemoryMercurePublisher` for tests).
- `MercureProcessorDecorator<R, P>` implements both `Processor` (for static composition) and `ErasedProcessor` (for runtime decoration via `App::decorate_processor`).
- Resources annotated with `#[api(mercure)]` or `#[api(mercure(private = true, include_collection = true))]` record static `MercureMetadata` on `ResourceMetadata`.
- When `App::mercure(hub_url, publisher)` is configured:
  - Responses for Mercure-enabled resources append `Link: <hub_url>; rel="mercure"` alongside the Hydra `Link` header (never overwriting it).
  - `App::build()` automatically decorates processors of Mercure-enabled resources with `MercureProcessorDecorator`.
- Delete operations publish `{ "@id": "<canonical_iri>" }` so subscribers remove stale items consistently with API Platform's Mercure convention.

### 2. HTTP Caching & Conditional `304 Not Modified` (`veyrheim-cache`)

- `CacheHeadersConfig` is a `Copy`, `const`-constructible descriptor attached via `#[api(cache(...))]` on resources or operations, or globally via `App::default_cache_headers(...)`.
- Strong ETags are computed deterministically over the serialized JSON-LD body bytes using an embedded, zero-unsafe SHA-256 implementation (`"<hex>"`), ensuring RFC 9110 compliance with zero extra crypto dependencies.
- `If-None-Match` is evaluated using RFC 9110 weak comparison (`*`, comma-separated lists, `W/"..."`, `"..."`); matching `GET` responses return `304 Not Modified` with `ETag`, `Cache-Control`, `Vary`, `Cache-Tags`, and `Link` headers and an empty body.
- `Cache-Tags` headers emit all canonical IRIs represented in the response (`@id` of the item or collection, every `hydra:member` `@id`, and IRI relation references) so Varnish, Souin, or CDN proxies can invalidate affected views precisely.

### 3. IRI-Based Cache Invalidation (`CachePurger`)

- `CachePurger` is an async trait (`async fn purge(&self, iris: &[String]) -> Result<(), CacheError>`) with two built-in implementations:
  - `VarnishBanPurger`: issues HTTP `BAN` requests carrying `ApiPlatform-Ban-Regex` (or a configurable header) against Varnish / Souin proxies via `reqwest`.
  - `InMemoryCachePurger`: records purged IRI tags and optionally evicts entries from an in-process tag-indexed response store.
- Registering `App::cache_purger(purger)` automatically decorates resource processors at `App::build()` so every successful `POST`, `PUT`, `PATCH`, or `DELETE` purges the resource's canonical IRI, its collection base path, and any related IRIs present in `previous_data` or the updated resource.

## Consequences

- Resources remain 100% pure API contracts; neither persistence code nor domain DTOs depend on Mercure or cache proxies.
- Both `mercure` and `cache` remain opt-in Cargo features (`--no-default-features` stays lean and compiles cleanly without `veyrheim-mercure` or `veyrheim-cache`).
- Real HTTP tests can validate Mercure publishing (both against an in-process mock HTTP hub and in-memory) and Varnish `BAN` invalidation without external Docker services in CI.

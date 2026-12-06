# `veyrheim-cache`

[![crates.io](https://img.shields.io/crates/v/veyrheim-cache.svg)](https://crates.io/crates/veyrheim-cache)
[![docs.rs](https://docs.rs/veyrheim-cache/badge.svg)](https://docs.rs/veyrheim-cache)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

HTTP caching headers (`ETag`, `Last-Modified`, `Cache-Control`, `Vary`, `Cache-Tags`) and IRI-based cache invalidation (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`) for [Veyrheim](https://veyrheim.dev).

## Installation

Enable the `cache` feature on `veyrheim` (recommended) or depend on `veyrheim-cache` directly:

```toml
[dependencies]
veyrheim-cache = "0.5"
```

## Capabilities

- **HTTP caching headers (`headers`)**: Deterministic SHA-256 strong and weak `ETag` computation (`compute_strong_etag`, `compute_weak_etag`), `If-None-Match` (`matches_if_none_match`) and `If-Modified-Since` (`is_not_modified_since`) conditional request checks, `Cache-Control` and `Vary` formatting, and JSON-LD `@id` `Cache-Tags` extraction (`extract_cache_tags`).
- **IRI cache invalidation (`purger`)**: `CachePurger` trait, `VarnishBanPurger` (escaped regex `BAN` requests across one or more proxy endpoints), `InMemoryCachePurger` for tests, and `InvalidatingProcessorDecorator` / `cache_invalidation_decorator` for automatic invalidation on write operations with configurable `fail_open` behavior.

## Example

```rust,ignore
use std::sync::Arc;
use veyrheim_cache::{VarnishBanPurger, compute_strong_etag, matches_if_none_match};

let etag = compute_strong_etag(br#"{"@id":"/books/1"}"#);
assert!(matches_if_none_match(&etag, &etag));

let purger = Arc::new(VarnishBanPurger::new(["http://varnish:80"]));
```

## Documentation and community

- [API documentation (`docs.rs/veyrheim-cache`)](https://docs.rs/veyrheim-cache)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0006: HTTP Caching Architecture](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0006-http-caching.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

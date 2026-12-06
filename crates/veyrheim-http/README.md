# `veyrheim-http`

[![crates.io](https://img.shields.io/crates/v/veyrheim-http.svg)](https://crates.io/crates/veyrheim-http)
[![docs.rs](https://docs.rs/veyrheim-http/badge.svg)](https://docs.rs/veyrheim-http)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

HTTP transport layer, `App` builder, request pipelines, strict JSON-LD content negotiation, startup dependency resolution, and interactive documentation routes for [Veyrheim](https://veyrheim.dev).

Most applications import `App` and `BuiltApp` from the [`veyrheim`](https://crates.io/crates/veyrheim) facade crate.

## Installation

```toml
[dependencies]
veyrheim-http = { version = "0.5", features = ["openapi", "swagger-ui", "redoc", "scalar", "cache"] }
```

## Feature flags

| Feature | Default | Description |
| --- | --- | --- |
| `openapi` | yes | Mounts OpenAPI 3.1 (`/docs.json`) and JSON Schema Draft 2020-12 (`/schemas/{ShortName}.json`) routes |
| `swagger-ui` | no | Mounts Swagger UI at `/docs` |
| `redoc` | no | Mounts ReDoc at `/redoc` |
| `scalar` | no | Mounts Scalar API Reference at `/scalar` |
| `cache` | no | Emits `ETag`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`, `304 Not Modified`, and IRI cache invalidation |
| `auto-discovery` | no | Registers resources submitted via `inventory` when `App::discover_resources()` is called |

## Example

```rust,ignore
use veyrheim_http::App;

let app = App::new()
    .title("Bookstore API")
    .version("1.0.0")
    .api_prefix("/api")
    .state(db)
    .resource::<Book>()
    .build()?;

let router = app.into_router();
```

## Documentation and community

- [API documentation (`docs.rs/veyrheim-http`)](https://docs.rs/veyrheim-http)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0002: Content Negotiation and JSON-LD `@context`](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0002-content-negotiation-and-jsonld.md)
- [ADR 0005: Extensibility and Security](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0005-extensibility-and-security.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

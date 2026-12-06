<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg" />
    <img alt="Veyrheim" src="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg" width="240" />
  </picture>
</p>

<p align="center">
  <a href="https://crates.io/crates/veyrheim"><img alt="crates.io" src="https://img.shields.io/crates/v/veyrheim.svg" /></a>
  <a href="https://docs.rs/veyrheim"><img alt="docs.rs" src="https://docs.rs/veyrheim/badge.svg" /></a>
  <a href="https://github.com/Veyrheim/veyrheim/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Veyrheim/veyrheim/actions/workflows/ci.yml/badge.svg" /></a>
  <img alt="MSRV 1.94" src="https://img.shields.io/badge/MSRV-1.94%2B-orange.svg" />
  <a href="https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg" /></a>
</p>

`veyrheim` is the main library crate for the **Veyrheim** compile-time JSON-LD and Hydra REST API framework for Rust. It ships `core`, `jsonld`, and standalone `schema` modules unconditionally (zero HTTP, OpenAPI, ORM, or `reqwest` dependencies) and gates `macros`, `http`, `openapi`, `orm`, `cache`, `varnish`, `auto-discovery`, and `test-utils` behind Cargo feature flags.

## Installation

Add `veyrheim` to your `Cargo.toml` (requires Rust 1.94+):

```toml
[dependencies]
veyrheim = { version = "0.6", features = ["openapi", "swagger-ui", "redoc", "scalar", "orm", "cache"] }

[dev-dependencies]
veyrheim = { version = "0.6", features = ["test-utils"] }
```

## Feature flags

| Feature | Default | Description |
| --- | --- | --- |
| `macros` | yes | Procedural macros (`#[derive(ApiResource)]`, `#[derive(ApiDto)]`, `#[provider]`, `#[processor]`) via `veyrheim-macros` |
| `http` | yes | HTTP transport layer, request pipelines, content negotiation, `/schemas/*.json`, and `App` builder |
| `openapi` | yes | OpenAPI 3.1 specification generation and `/docs.json` endpoint via `utoipa` |
| `swagger-ui` | no | Mounts interactive Swagger UI at `/docs` |
| `redoc` | no | Mounts ReDoc at `/redoc` |
| `scalar` | no | Mounts Scalar API Reference at `/scalar` |
| `orm` | no | Reusable SeaORM helpers, `OrmProvider`, `OrmProcessor`, `connect`, and filter/pagination builders |
| `cache` | no | Pure-Rust HTTP `ETag`, `304 Not Modified`, `Cache-Control`, `Vary`, `Cache-Tags`, and `InMemoryCachePurger` (zero `reqwest`) |
| `varnish` | no | Enables `cache` plus `reqwest`-backed `VarnishBanPurger` for Varnish and Souin `BAN` invalidation |
| `auto-discovery` | no | Compile-time resource registration via `inventory` (implies `http`) |
| `test-utils` | no | In-process `TestClient`, JSON-LD / Hydra / JSON Schema assertions, and in-memory fakes under `veyrheim::test` (implies `http`, zero `utoipa`) |
| `full` | no | Enables `macros`, `http`, `openapi`, `swagger-ui`, `redoc`, `scalar`, `orm`, `cache`, `varnish`, and `auto-discovery` |

## Example

```rust,ignore
use veyrheim::{ApiResource, App, Decimal, Iri, Uuid};
use veyrheim::orm::{OrmProcessor, OrmProvider};

#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    provider = OrmProvider<Book>,
    processor = OrmProcessor<Book>,
    validate,
    operations(get, get_collection, post, put, patch, delete),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial"), sortable)]
    #[garde(length(min = 1, max = 200))]
    pub title: String,
    #[api(read, write, filter(range))]
    pub price: Decimal,
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,
}
```

## Documentation and community

- [Guides and reference (`veyrheim.dev`)](https://veyrheim.dev)
- [API documentation (`docs.rs/veyrheim`)](https://docs.rs/veyrheim)
- [Architecture Decision Records](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/README.md)
- [Changelog](https://github.com/Veyrheim/veyrheim/blob/main/CHANGELOG.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

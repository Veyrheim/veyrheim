# Design Principles & Workspace Layout

Veyrheim is structured as a modular Cargo workspace so the core domain and macro metadata remain
independent of HTTP servers and database libraries.

## Crate Overview

| Crate | Responsibility |
| --- | --- |
| `veyrheim` | Facade crate re-exporting sub-crates behind Cargo feature flags |
| `veyrheim-core` | Metadata types, `ItemProvider`, `CollectionProvider`, `Processor`, typed contexts, `Page<R>`, `Iri<T>`, `Embedded<T>`, security expressions & voters, lifecycle hooks, errors, filters (no Axum, no SeaORM) |
| `veyrheim-macros` | `#[derive(ApiResource)]`, `#[provider(...)]`, and `#[processor(...)]` proc macros with spanned compile errors |
| `veyrheim-jsonld` | JSON-LD / Hydra serialization, `@context`, collections, views, search, entrypoint, Hydra docs |
| `veyrheim-openapi` | OpenAPI 3.1 + JSON Schema Draft 2020-12 generation (`utoipa`) |
| `veyrheim-axum` | Axum router, request pipelines, content negotiation, provider/processor registry & startup DI, decorators, benchmarks |
| `veyrheim-seaorm` | Reusable SeaORM helpers (`apply_filters`, `apply_order`, `paginate`, `paginate_cursor`, `ensure_iri_exists`, error conversion) |
| `veyrheim-mercure` | Mercure real-time JSON-LD publishing (`Processor` decorator, HS256 JWT, `HttpMercurePublisher`, `InMemoryMercurePublisher`) |
| `veyrheim-cache` | HTTP caching (SHA-256 `ETag`, `304`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`) and IRI invalidation (`VarnishBanPurger`, `InMemoryCachePurger`) |
| `veyrheim-test` | In-process `TestClient`, JSON-LD / Hydra / JSON Schema assertions, `InMemoryStore` and `StaticFixtureProvider` fakes |
| `veyrheim-cli` | Scaffolding (`veyrheim new`, `veyrheim make:resource`) and OpenAPI 3.1 TypeScript SDK generation (`veyrheim generate:ts`) |

## Architecture Decision Records

Detailed design rationales live in `docs/adr/`:

- **ADR 0001** — Resource contract, state traits, async trait shape, request flows, and registry.
- **ADR 0002** — Content negotiation, `application/json` compatibility alias, and `@context` strategy.
- **ADR 0003** — Validation crate evaluation (`garde` vs `validator`).
- **ADR 0004** — Phase 2 data layer design (`{Resource}Filterable`, relations, subresources, pagination, groups, name converters).
- **ADR 0005** — Phase 4 extensibility & security architecture (compile-time `SecurityExpr`, voters, authenticators, lifecycle hooks, decoration, custom ops, enum resources, messenger, auto-discovery).
- **ADR 0006** — Phase 5 Mercure real-time publishing & HTTP caching / Varnish invalidation architecture.

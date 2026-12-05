# Design Principles & Workspace Layout

Veyrheim is structured as a modular Cargo workspace so the core domain and macro metadata remain
independent of HTTP servers and database libraries.

## Crate Overview

| Crate | Responsibility |
| --- | --- |
| `veyrheim` | Facade crate re-exporting sub-crates behind Cargo feature flags |
| `veyrheim-core` | Metadata types, `ItemProvider`, `CollectionProvider`, `Processor`, typed contexts, `Page<R>`, `Iri<T>`, `Embedded<T>`, errors, filters (no Axum, no SeaORM) |
| `veyrheim-macros` | `#[derive(ApiResource)]` and attribute macros with spanned compile errors |
| `veyrheim-jsonld` | JSON-LD / Hydra serialization, `@context`, collections, entrypoint, Hydra docs |
| `veyrheim-openapi` | OpenAPI 3.1 + JSON-LD-flavored JSON Schema generation (`utoipa`) |
| `veyrheim-axum` | Axum router, request pipelines, content negotiation, provider/processor registry |
| `veyrheim-seaorm` | Reusable SeaORM helpers (`apply_filters`, `apply_order`, `paginate`, IRI helpers, error conversion) |
| `veyrheim-mercure` | Mercure real-time JSON-LD publishing (`Processor` decorator) |
| `veyrheim-cache` | HTTP caching (`ETag`, `Cache-Control`, `Vary`) and IRI invalidation |
| `veyrheim-test` | In-process test client, JSON-LD/Hydra assertions, in-memory fakes |
| `veyrheim-cli` | Scaffolding (`veyrheim new`, `veyrheim make:resource`) and TypeScript generation |

## Architecture Decision Records

Detailed design rationales live in `docs/adr/`:

- **ADR 0001** — Resource contract, state traits, async trait shape, request flows, and registry.
- **ADR 0002** — Content negotiation, `application/json` compatibility alias, and `@context` strategy.
- **ADR 0003** — Validation crate evaluation (`garde` vs `validator`).

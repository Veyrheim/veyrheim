# Veyrheim

A compile-time **JSON-LD / Hydra** REST API framework for Rust inspired by PHP **API Platform** (v4.2+).

Declare API resources with `#[derive(ApiResource)]` and pair each operation with an explicit state **provider** or **processor**. Veyrheim generates static metadata, typed DTOs per serialization group, typed filter/order inputs, Axum request pipelines, Hydra hypermedia responses, and OpenAPI 3.1 documentation — with zero runtime reflection and zero ORM coupling on your resources.

## Fixed Design Pillars

1. **JSON-LD + Hydra is the sole wire format.** No plain JSON, JSON:API, HAL, CSV, XML, YAML, GraphQL, or gRPC.
2. **Resources are pure API contracts.** A resource struct never carries persistence entities, table names, or object-mapper attributes.
3. **Explicit per-operation data access.** Every operation declares its `ItemProvider`, `CollectionProvider`, and/or `Processor`. Providers and processors own all data access and mapping.
4. **Compile-time safety everywhere it counts.** Missing operation providers/processors, mismatched trait implementations, invalid macro attributes, and unmapped filterable columns are caught by `rustc`.

## Target Developer Experience

```rust,ignore
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    pagination(items_per_page = 30, client_items_per_page = true),
    order(title = "asc"),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial"), sortable, iri = "https://schema.org/name")]
    pub title: String,
    #[api(read, write, filter(range))]
    pub price: Decimal,
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,
    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}
```

## Workspace Layout

```text
veyrheim/
├── crates/
│   ├── veyrheim/           # Facade crate, re-exports, feature flags
│   ├── veyrheim-core/      # Metadata, provider/processor traits, contexts, Page<R>, Iri<T>/Embedded<T>, errors (no HTTP, no DB)
│   ├── veyrheim-macros/    # Proc macros (#[derive(ApiResource)], filters, properties, operations)
│   ├── veyrheim-axum/      # Axum HTTP layer, request flows, content negotiation, provider/processor registry
│   ├── veyrheim-seaorm/    # Reusable SeaORM helpers (filters, order, paginate, IRI helpers, error conversion)
│   ├── veyrheim-jsonld/    # JSON-LD/Hydra serializer, @context, collections, views, search, Hydra docs, entrypoint
│   ├── veyrheim-openapi/   # OpenAPI 3.1 + JSON-LD-flavored JSON Schema from metadata
│   ├── veyrheim-mercure/   # Mercure real-time JSON-LD publishing (Processor decorator)
│   ├── veyrheim-cache/     # HTTP cache (ETag, Cache-Control, Vary) and IRI invalidation
│   ├── veyrheim-test/      # Test client, JSON-LD/Hydra assertions, in-memory fakes
│   └── veyrheim-cli/       # Project scaffolding, make:resource, TypeScript client generation
├── examples/
│   └── bookstore/          # End-to-end example (SeaORM + non-SQL providers)
├── docs/
│   ├── adr/                # Architecture Decision Records
│   └── guide/              # mdBook user guide
└── PARITY.md               # API Platform feature parity matrix
```

## Documentation & Planning

- [Architecture Decision Records](docs/adr/README.md)
  - [ADR 0001 — Core Architecture](docs/adr/0001-architecture.md)
  - [ADR 0002 — Content Negotiation & JSON-LD `@context`](docs/adr/0002-content-negotiation-and-jsonld.md)
  - [ADR 0003 — Validation Engine (`garde` vs `validator`)](docs/adr/0003-validation-crate.md)
  - [ADR 0004 — Phase 2 Data Layer Design](docs/adr/0004-phase2-data-layer.md)
  - [ADR 0005 — Phase 4 Extensibility & Security Architecture](docs/adr/0005-phase4-extensibility-and-security.md)
  - [ADR 0006 — Phase 5 Real-Time Mercure Publishing & HTTP Caching Architecture](docs/adr/0006-phase5-mercure-and-caching.md)
- [Feature Parity Matrix (`PARITY.md`)](PARITY.md)
- [User Guide (`docs/guide/`)](docs/guide/src/SUMMARY.md)

## Delivery Roadmap

- **Phase 0 (done):** Architecture ADRs, `PARITY.md`, workspace skeleton, Makefile, CI, guide skeleton, README.
- **Phase 1 (done):** MVP (`#[derive(ApiResource)]`, traits & contexts, registry with fail-fast `build()`, GET/GetCollection/POST/PATCH/DELETE, JSON-LD + `hydra:Collection`, Hydra errors, strict content negotiation, OpenAPI 3.1 + Swagger UI, initial `veyrheim-seaorm`, `bookstore` Book example with UUID v7 primary keys & real HTTP + SQLite integration tests, `trybuild` tests).
- **Phase 2 (done):** All filters & `{Resource}Filterable` exhaustive mapping, `apply_filters`/`apply_order`, numbered/partial/cursor pagination, `hydra:search` & query-preserving `hydra:view`, `garde` validation & validation groups, `Iri<T>`/`Embedded<T>` (with `max_depth`), subresources, name converters (`camelCase`/`snake_case`), named serialization groups, `PUT`, and expanded `bookstore` (`Author`, `Book`, `Review`).
- **Phase 3 (done):** Hydra Entrypoint (`/`), standalone `/contexts/{ShortName}` + `/contexts/{Entrypoint,Error,ConstraintViolation}`, `hydra:ApiDocumentation` (`/docs.jsonld`), RFC 8288 Hydra `Link` headers, operation overrides (`status`, `deprecated`, `sunset`), enriched OpenAPI 3.1 (Hydra view/search/violation schemas, examples, security schemes), JSON Schema Draft 2020-12 export (`/schemas/{ShortName}.json`), built-in ReDoc & Scalar UIs, plus `#[provider]` / `#[processor]` impl macros with `App::state(...)` startup DI.
- **Phase 4 (done):** Compile-time security expressions & typed guards (`security`, `security_post_denormalize`, property-level security), `SecurityVoter`, pluggable `Authenticator` + HS256 JWT example, `LifecycleHook` stages (`PreRead`..`PostProcess`), `App::decorate_*` provider/processor decoration, resource-level `provider`/`processor` shorthand, custom operations & per-operation `input`/`output` DTOs, zero-config enum resources, non-SQL provider example, async `messenger` dispatch (`202 Accepted`), and opt-in `inventory` auto-discovery.
- **Phase 5 (done):** Mercure real-time JSON-LD publishing (`veyrheim-mercure`, `#[api(mercure)]`, `HttpMercurePublisher`, `InMemoryMercurePublisher`, `Link: <hub>; rel="mercure"`), HTTP caching (`veyrheim-cache`, `#[api(cache(...))]`, strong SHA-256 `ETag`, `If-None-Match` -> `304 Not Modified`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`), and IRI/tag cache invalidation (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`).
- **Phase 6 (next):** `veyrheim-test`, `veyrheim-cli`, TypeScript client generation, full mdBook guide, Axum baseline benchmarks.

## Development

Requires **Rust 1.94+** (Edition 2024).

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo test --workspace --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```

## License

Dual-licensed under MIT or Apache-2.0.

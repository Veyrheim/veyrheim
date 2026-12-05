<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/svg/veyrheim-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/svg/veyrheim-logo-light.svg" />
    <img alt="Veyrheim" src="assets/brand/svg/veyrheim-logo-light.svg" width="272" />
  </picture>
</p>

<p align="center">
  A compile-time <strong>JSON-LD / Hydra</strong> REST API framework for Rust (Edition 2024) inspired by PHP <strong>API Platform</strong> (v4.2+).
</p>

Declare API resources with `#[derive(ApiResource)]` and pair each operation with an explicit state **provider** or **processor**. Veyrheim generates static metadata, typed DTOs per serialization group, exhaustive `{Resource}Filterable` enums, Axum request pipelines, Hydra hypermedia responses, OpenAPI 3.1 + JSON Schema Draft 2020-12 documentation, real-time Mercure updates, and HTTP caching — with zero runtime reflection and zero ORM coupling on your resources.

## Fixed Design Pillars

1. **JSON-LD + Hydra is the sole wire format.** No plain JSON, JSON:API, HAL, CSV, XML, YAML, GraphQL, or gRPC.
2. **Resources are pure API contracts.** A resource struct never carries persistence entities, table names, or object-mapper attributes.
3. **Explicit per-operation data access.** Every operation declares its `ItemProvider`, `CollectionProvider`, and/or `Processor`. Providers and processors own all data access and mapping.
4. **Compile-time safety everywhere it counts.** Missing operation providers/processors, mismatched trait implementations, invalid macro attributes, invalid security expressions, and unmapped filterable columns are caught by `rustc`.

## Developer Experience

```rust,ignore
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    pagination(items_per_page = 30, client_items_per_page = true),
    order(title = "asc"),
    cache(etag, max_age = 60, shared_max_age = 300),
    mercure(public),
    validate,
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor, security = "is_granted('ROLE_EDITOR')"),
        put(provider = BookItemProvider, processor = UpdateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial"), sortable, iri = "https://schema.org/name")]
    #[garde(length(min = 1, max = 200))]
    pub title: String,
    #[api(read, write, filter(range))]
    pub price: Decimal,
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,
    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}
```

Write providers and processors with zero struct boilerplate using `#[veyrheim::provider(...)]` and `#[veyrheim::processor(...)]` + `App::state(...)`:

```rust,ignore
#[veyrheim::provider(db: DatabaseConnection)]
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        let query = entity::Entity::find()
            .apply_filters(ctx.filters(), book_column)
            .apply_order(ctx.order(), book_column);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}
```

## Quickstart with `veyrheim-cli` & `veyrheim-test`

```bash
# Scaffold a new project (add --seaorm for SQLite/SeaORM entities & mappers)
cargo run -p veyrheim-cli -- new acme-api --resource Product --seaorm

# Generate a vertical resource slice (pure contract + providers + processors)
cargo run -p veyrheim-cli -- make:resource Article \
  --seaorm \
  --fields "title:String,views:i32,summary:Option<String>"

# Generate TypeScript interfaces and a typed JSON-LD / Hydra fetch client
cargo run -p veyrheim-cli -- generate:ts \
  --input http://127.0.0.1:3000/docs.json \
  --output frontend/src/api.ts
```

Test full JSON-LD / Hydra request pipelines in-process with `veyrheim-test`:

```rust,ignore
let client = TestClient::from_app(app).with_bearer_token(jwt);
client
    .post("/products", &json!({ "name": "Compass" }))
    .await
    .assert_created()
    .assert_jsonld_content_type()
    .assert_matches_resource_schema::<Product>()
    .assert_json_contains(&json!({ "name": "Compass" }));
```

## Performance vs Raw Axum

Measured with `make bench-quick` (`crates/veyrheim-axum/benches/vs_raw_axum.rs`, in-memory store, release profile):

| Workload | Raw Axum | Veyrheim | Delta |
| --- | --- | --- | --- |
| `GET /items/{id}` (JSON-LD item + negotiation + Hydra `Link`) | `1.26 µs` | `1.90 µs` | `+0.64 µs` |
| `GET /items?page=1&itemsPerPage=30` (`hydra:Collection` + `view` + `search`) | `22.05 µs` | `21.72 µs` | `-0.33 µs` |
| `POST /items` (`garde` validation + `201 Created` JSON-LD) | `2.42 µs` | `3.08 µs` | `+0.66 µs` |

## Workspace Layout

```text
veyrheim/
├── assets/
│   └── brand/              # Bindrune Shield SVG/PNG logo kit, design tokens (CSS/JSON), and Design System spec
├── crates/
│   ├── veyrheim/           # Facade crate, re-exports, feature flags
│   ├── veyrheim-core/      # Metadata, provider/processor traits, contexts, Page<R>, Iri<T>/Embedded<T>, security, hooks, filters (no HTTP, no DB)
│   ├── veyrheim-macros/    # Proc macros (#[derive(ApiResource)], #[provider], #[processor])
│   ├── veyrheim-axum/      # Axum HTTP layer, request flows, content negotiation, startup DI registry, decorators, Criterion benchmarks
│   ├── veyrheim-seaorm/    # Reusable SeaORM helpers (filters, order, paginate, paginate_cursor, ensure_iri_exists, error conversion)
│   ├── veyrheim-jsonld/    # JSON-LD/Hydra serializer, @context, collections, views, search, Hydra docs, entrypoint
│   ├── veyrheim-openapi/   # OpenAPI 3.1 + JSON Schema Draft 2020-12 from compile-time metadata
│   ├── veyrheim-mercure/   # Mercure real-time JSON-LD publishing (Processor decorator + HS256 JWT)
│   ├── veyrheim-cache/     # HTTP caching (SHA-256 ETag, 304, Cache-Control, Vary, Cache-Tags) and Varnish/in-memory IRI purging
│   ├── veyrheim-test/      # In-process TestClient, JSON-LD/Hydra/Schema assertions, InMemoryStore & StaticFixtureProvider fakes
│   └── veyrheim-cli/       # Project scaffolding (new), make:resource, OpenAPI 3.1 TypeScript SDK generator (generate:ts)
├── examples/
│   └── bookstore/          # End-to-end reference API (SeaORM + non-SQL FeaturedQuote + JWT + Mercure + caching)
├── docs/
│   ├── adr/                # Architecture Decision Records (ADRs 0001–0006)
│   └── site/               # Fumadocs documentation site (Next.js + MDX static export)
└── PARITY.md               # API Platform v4.2+ feature parity matrix
```

## Documentation & ADRs

- [Architecture Decision Records](docs/adr/README.md)
  - [ADR 0001 — Core Architecture](docs/adr/0001-architecture.md)
  - [ADR 0002 — Content Negotiation & JSON-LD `@context`](docs/adr/0002-content-negotiation-and-jsonld.md)
  - [ADR 0003 — Validation Engine (`garde` vs `validator`)](docs/adr/0003-validation-crate.md)
  - [ADR 0004 — Phase 2 Data Layer Design](docs/adr/0004-phase2-data-layer.md)
  - [ADR 0005 — Phase 4 Extensibility & Security Architecture](docs/adr/0005-phase4-extensibility-and-security.md)
  - [ADR 0006 — Phase 5 Real-Time Mercure Publishing & HTTP Caching Architecture](docs/adr/0006-phase5-mercure-and-caching.md)
- [Feature Parity Matrix (`PARITY.md`)](PARITY.md)
- [Framework Documentation (`docs/site/`, Fumadocs)](docs/site/content/docs/index.mdx)
- [Brand & Design System (`assets/brand/DESIGN_SYSTEM.md`)](assets/brand/DESIGN_SYSTEM.md)

## Delivery Roadmap

- **Phase 0 (done):** Architecture ADRs, `PARITY.md`, workspace skeleton, Makefile, CI, guide skeleton, README.
- **Phase 1 (done):** MVP (`#[derive(ApiResource)]`, traits & contexts, registry with fail-fast `build()`, GET/GetCollection/POST/PATCH/DELETE, JSON-LD + `hydra:Collection`, Hydra errors, strict content negotiation, OpenAPI 3.1 + Swagger UI, initial `veyrheim-seaorm`, `bookstore` Book example with UUID v7 primary keys & real HTTP + SQLite integration tests, `trybuild` tests).
- **Phase 2 (done):** All filters & `{Resource}Filterable` exhaustive mapping, `apply_filters`/`apply_order`, numbered/partial/cursor pagination, `hydra:search` & query-preserving `hydra:view`, `garde` validation & validation groups, `Iri<T>`/`Embedded<T>` (with `max_depth`), subresources, name converters (`camelCase`/`snake_case`), named serialization groups, `PUT`, and expanded `bookstore` (`Author`, `Book`, `Review`).
- **Phase 3 (done):** Hydra Entrypoint (`/`), standalone `/contexts/{ShortName}` + `/contexts/{Entrypoint,Error,ConstraintViolation}`, `hydra:ApiDocumentation` (`/docs.jsonld`), RFC 8288 Hydra `Link` headers, operation overrides (`status`, `deprecated`, `sunset`), enriched OpenAPI 3.1 (Hydra view/search/violation schemas, examples, security schemes), JSON Schema Draft 2020-12 export (`/schemas/{ShortName}.json`), built-in ReDoc & Scalar UIs, plus `#[provider]` / `#[processor]` impl macros with `App::state(...)` startup DI.
- **Phase 4 (done):** Compile-time security expressions & typed guards (`security`, `security_post_denormalize`, property-level security), `SecurityVoter`, pluggable `Authenticator` + HS256 JWT example, `LifecycleHook` stages (`PreRead`..`PostProcess`), `App::decorate_*` provider/processor decoration, resource-level `provider`/`processor` shorthand, custom operations & per-operation `input`/`output` DTOs, zero-config enum resources, non-SQL provider example, async `messenger` dispatch (`202 Accepted`), and opt-in `inventory` auto-discovery.
- **Phase 5 (done):** Mercure real-time JSON-LD publishing (`veyrheim-mercure`, `#[api(mercure)]`, `HttpMercurePublisher`, `InMemoryMercurePublisher`, `Link: <hub>; rel="mercure"`), HTTP caching (`veyrheim-cache`, `#[api(cache(...))]`, strong SHA-256 `ETag`, `If-None-Match` -> `304 Not Modified`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`), and IRI/tag cache invalidation (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`).
- **Phase 6 (done):** `veyrheim-test` (`TestClient`, JSON-LD/Hydra/JSON Schema Draft 2020-12 assertions, `InMemoryStore` & `StaticFixtureProvider`), `veyrheim-cli` (`veyrheim new`, `veyrheim make:resource`, `veyrheim generate:ts`), Fumadocs documentation site (`docs/site/`), and Criterion Axum baseline benchmarks (`make bench`).

## Development

Requires **Rust 1.94+** (Edition 2024). Run `make help` for all development, production, testing, benchmarking, and documentation targets:

```bash
make dev                  # Start seeded bookstore dev server and open landing page
make run-bookstore-prod   # Build & run optimized release bookstore binary
make docs-dev             # Run the Fumadocs documentation site locally
make bench-quick          # Run Criterion benchmarks vs raw Axum
make ci                   # fmt-check, clippy (-D warnings), test (--all-features & --no-default-features), strict rustdoc
```

## License

Dual-licensed under MIT or Apache-2.0.

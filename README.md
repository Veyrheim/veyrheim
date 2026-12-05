<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/svg/veyrheim-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/svg/veyrheim-logo-light.svg" />
    <img alt="Veyrheim" src="assets/brand/svg/veyrheim-logo-light.svg" width="272" />
  </picture>
</p>

<p align="center">
  A compile-time <strong>JSON-LD / Hydra</strong> REST API framework for Rust (Edition 2024).
</p>

Declare API resources with `#[derive(ApiResource)]` and pair each operation with an explicit state **provider** or **processor**. Veyrheim generates static metadata, typed DTOs per serialization group, exhaustive `{Resource}Filterable` enums, HTTP request pipelines, Hydra hypermedia responses, OpenAPI 3.1 and JSON Schema Draft 2020-12 documentation, and HTTP caching with zero runtime reflection and zero ORM coupling on your resources.

## Fixed design pillars

1. **JSON-LD and Hydra is the sole wire format.** No plain JSON, JSON:API, HAL, CSV, XML, YAML, GraphQL, or gRPC.
2. **Resources are pure API contracts.** A resource struct never carries persistence entities, table names, or object-mapper attributes.
3. **Explicit per-operation data access.** Every operation declares its `ItemProvider`, `CollectionProvider`, or `Processor`. Providers and processors own all data access and mapping.
4. **Compile-time safety everywhere it counts.** Missing operation providers or processors, mismatched trait implementations, invalid macro attributes, invalid security expressions, and unmapped filterable columns fail in `rustc`.

## Developer experience

```rust,ignore
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    pagination(items_per_page = 30, client_items_per_page = true),
    order(title = "asc"),
    cache(etag, max_age = 60, shared_max_age = 300),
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

Write providers and processors without struct boilerplate using `#[veyrheim::provider(...)]`, `#[veyrheim::processor(...)]`, and `App::state(...)`:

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

## Quickstart with `veyrheim-cli` and `veyrheim-test`

```bash
# Scaffold a new project (add --orm for SQLite ORM entities and mappers)
cargo run -p veyrheim-cli -- new acme-api --resource Product --orm

# Generate a vertical resource slice (pure contract + providers + processors)
cargo run -p veyrheim-cli -- make:resource Article \
  --orm \
  --fields "title:String,views:i32,summary:Option<String>"

# Generate TypeScript interfaces and a typed JSON-LD / Hydra fetch client
cargo run -p veyrheim-cli -- generate:ts \
  --input http://127.0.0.1:3000/docs.json \
  --output frontend/src/api.ts
```

Test full JSON-LD and Hydra request pipelines in-process with `veyrheim-test`:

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

## Performance vs raw HTTP router

Measured with `make bench-quick` (`crates/veyrheim-http/benches/http_overhead.rs`, in-memory store, release profile):

| Workload | Raw HTTP router | Veyrheim | Delta |
| --- | --- | --- | --- |
| `GET /items/{id}` (JSON-LD item, negotiation, Hydra `Link`) | `1.26 µs` | `1.90 µs` | `+0.64 µs` |
| `GET /items?page=1&itemsPerPage=30` (`hydra:Collection`, `view`, `search`) | `22.05 µs` | `21.72 µs` | `-0.33 µs` |
| `POST /items` (validation and `201 Created` JSON-LD) | `2.42 µs` | `3.08 µs` | `+0.66 µs` |

## Workspace layout

```text
veyrheim/
├── assets/
│   └── brand/              # Bindrune Shield SVG/PNG logo kit, design tokens (CSS/JSON), and Design System spec
├── crates/
│   ├── veyrheim/           # Facade crate, re-exports, feature flags
│   ├── veyrheim-core/      # Metadata, provider/processor traits, contexts, Page<R>, Iri<T>/Embedded<T>, security, hooks, filters (no HTTP, no DB)
│   ├── veyrheim-macros/    # Proc macros (#[derive(ApiResource)], #[provider], #[processor])
│   ├── veyrheim-http/      # HTTP transport layer, request flows, content negotiation, startup DI registry, decorators, Criterion benchmarks
│   ├── veyrheim-orm/       # Reusable ORM helpers (filters, order, paginate, paginate_cursor, ensure_iri_exists, error conversion)
│   ├── veyrheim-jsonld/    # JSON-LD/Hydra serializer, @context, collections, views, search, Hydra docs, entrypoint
│   ├── veyrheim-openapi/   # OpenAPI 3.1 and JSON Schema Draft 2020-12 from compile-time metadata
│   ├── veyrheim-cache/     # HTTP caching (SHA-256 ETag, 304, Cache-Control, Vary, Cache-Tags) and IRI cache purging
│   ├── veyrheim-test/      # In-process TestClient, JSON-LD/Hydra/Schema assertions, InMemoryStore and StaticFixtureProvider fakes
│   └── veyrheim-cli/       # Project scaffolding (new), make:resource, OpenAPI 3.1 TypeScript SDK generator (generate:ts)
├── examples/
│   └── bookstore/          # End-to-end reference API (ORM + non-SQL FeaturedQuote + JWT + HTTP caching)
└── docs/
    ├── adr/                # Architecture Decision Records (ADRs 0001 to 0006)
    └── site/               # Fumadocs documentation site (Next.js + MDX static export)
```

## Documentation and ADRs

- [Architecture Decision Records](docs/adr/README.md)
  - [ADR 0001: Core Architecture](docs/adr/0001-architecture.md)
  - [ADR 0002: Content Negotiation and JSON-LD `@context`](docs/adr/0002-content-negotiation-and-jsonld.md)
  - [ADR 0003: Validation Engine (`garde` vs `validator`)](docs/adr/0003-validation-crate.md)
  - [ADR 0004: Data Layer Design](docs/adr/0004-data-layer.md)
  - [ADR 0005: Extensibility and Security Architecture](docs/adr/0005-extensibility-and-security.md)
  - [ADR 0006: HTTP Caching Architecture](docs/adr/0006-http-caching.md)
- [Framework Documentation (`docs/site/`)](docs/site/content/docs/index.mdx)
- [Brand and Design System (`assets/brand/DESIGN_SYSTEM.md`)](assets/brand/DESIGN_SYSTEM.md)

## Capabilities

- **Contracts and code generation.** `#[derive(ApiResource)]`, `#[provider]`, and `#[processor]` macros with fail-fast `App::build()` dependency validation, typed read/write/patch DTOs, named serialization groups, name converters (`camelCase` and `snake_case`), zero-config enum resources, custom operations with typed `input` and `output` DTOs, and opt-in resource auto-discovery.
- **Data layer and querying.** Exhaustive `{Resource}Filterable` enums, `veyrheim-orm` query helpers (`apply_filters`, `apply_order`, `paginate`, `paginate_cursor`, `ensure_iri_exists`), numbered/partial/cursor pagination, `Iri<T>` and `Embedded<T>` relations with `max_depth`, typed subresources, `PUT` and RFC 7396 `PATCH`, and per-operation validation groups.
- **Hypermedia and API docs.** Strict `application/ld+json` negotiation, Hydra Entrypoint (`/`), standalone `/contexts/*` documents, `hydra:ApiDocumentation` (`/docs.jsonld`), RFC 8288 Hydra `Link` headers, `hydra:view` and `hydra:search`, operation overrides (`status`, `deprecated`, `sunset`), OpenAPI 3.1, JSON Schema Draft 2020-12 (`/schemas/{ShortName}.json`), and built-in Swagger UI, ReDoc, and Scalar routes.
- **Security and extensibility.** Compile-time `SecurityExpr` rules, typed guards (`security_fn`, `security_post_denormalize_fn`), property-level field redaction, `SecurityVoter`, pluggable `Authenticator`, `LifecycleHook` stages (`PreRead` to `PostProcess`), `App::decorate_*` provider and processor decoration, and async `messenger` dispatch (`202 Accepted`).
- **HTTP caching and invalidation.** `veyrheim-cache`, `#[api(cache(...))]`, strong SHA-256 `ETag`, conditional `If-None-Match` returning `304 Not Modified`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`, and IRI-based purging (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`).
- **Testing, CLI, and benchmarks.** `veyrheim-test` (`TestClient`, JSON-LD, Hydra, and JSON Schema Draft 2020-12 assertions, `InMemoryStore`, `StaticFixtureProvider`), `veyrheim-cli` (`veyrheim new`, `veyrheim make:resource`, `veyrheim generate:ts`), documentation site (`docs/site/`), reference `bookstore` example, and Criterion HTTP overhead benchmarks (`make bench`).

## Development

Requires **Rust 1.94+** (Edition 2024). Run `make help` for development, production, testing, benchmarking, and documentation targets:

```bash
make dev                  # Start seeded bookstore dev server and open landing page
make run-bookstore-prod   # Build and run optimized release bookstore binary
make docs-dev             # Run the documentation site locally
make bench-quick          # Run Criterion benchmarks vs raw HTTP router
make ci                   # fmt-check, clippy (-D warnings), test (--all-features & --no-default-features), strict rustdoc
```

## License

Dual-licensed under MIT or Apache-2.0.

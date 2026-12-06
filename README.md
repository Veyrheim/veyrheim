<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg" />
    <img alt="Veyrheim" src="https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg" width="272" />
  </picture>
</p>

<p align="center">
  A compile-time <strong>JSON-LD / Hydra</strong> REST API framework for Rust.
</p>

<p align="center">
  <a href="https://crates.io/crates/veyrheim"><img alt="crates.io" src="https://img.shields.io/crates/v/veyrheim.svg" /></a>
  <a href="https://docs.rs/veyrheim"><img alt="docs.rs" src="https://docs.rs/veyrheim/badge.svg" /></a>
  <a href="https://github.com/Veyrheim/veyrheim/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Veyrheim/veyrheim/actions/workflows/ci.yml/badge.svg" /></a>
  <img alt="MSRV 1.94" src="https://img.shields.io/badge/MSRV-1.94%2B-orange.svg" />
  <a href="LICENSE.md"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg" /></a>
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

Install the prebuilt `veyrheim` binary on macOS or Linux:

```bash
# https://veyrheim.dev/install.sh will also work once the custom domain is active
curl -fsSL https://veyrheim.vercel.app/install.sh | sh
```

Inside this repository, run the workspace binary with `make cli ARGS="..."`.

Create a project, generate a resource, apply SQL migrations, inspect routes, start the dev server, and generate a TypeScript client:

```bash
# Create a project with SQLite (or pass --db postgres or --db mysql to include compose.yaml)
veyrheim new acme-api --db sqlite
cd acme-api

# Generate an ORM-backed resource slice, diff the schema, and apply SQL migrations
veyrheim make:resource Article --fields "title:String,views:i32,summary:Option<String>"
veyrheim migrations:diff
veyrheim migrations:migrate

# Inspect mounted routes and start the dev server with hot reload
veyrheim route:list
veyrheim serve --open

# Generate TypeScript interfaces and a typed JSON-LD and Hydra fetch client
veyrheim generate:ts --input http://127.0.0.1:3000/docs.json --output frontend/src/api.ts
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

Measured with `make bench` (`crates/veyrheim-http/benches/http_overhead.rs`, in-memory store, release profile):

| Workload | Raw HTTP router | Veyrheim | Delta |
| --- | --- | --- | --- |
| `GET /items/{id}` (JSON-LD item, negotiation, Hydra `Link`) | `1.26 µs` | `1.90 µs` | `+0.64 µs` |
| `GET /items?page=1&itemsPerPage=30` (`hydra:Collection`, `view`, `search`) | `22.05 µs` | `21.72 µs` | `-0.33 µs` |
| `POST /items` (validation and `201 Created` JSON-LD) | `2.42 µs` | `3.08 µs` | `+0.66 µs` |

## Workspace layout

```text
veyrheim/
├── crates/
│   ├── veyrheim/           # Facade crate, re-exports, feature flags
│   ├── veyrheim-core/      # Metadata, provider/processor traits, contexts, Page<R>, Iri<T>/Embedded<T>, security, hooks, filters (no HTTP, no DB)
│   ├── veyrheim-macros/    # Proc macros (#[derive(ApiResource)], #[provider], #[processor])
│   ├── veyrheim-http/      # HTTP transport layer, request flows, content negotiation, startup DI registry, decorators, Criterion benchmarks
│   ├── veyrheim-orm/       # Reusable ORM helpers (OrmResource, OrmProvider, OrmProcessor, connect, filters, paginate, ensure_iri_exists, typed DbErr mapping)
│   ├── veyrheim-jsonld/    # JSON-LD/Hydra serializer, @context, collections, views, search, Hydra docs, entrypoint
│   ├── veyrheim-openapi/   # OpenAPI 3.1 (servers, tags, auto security, ApiDto refs) and JSON Schema Draft 2020-12
│   ├── veyrheim-cache/     # HTTP caching (SHA-256 ETag, 304, Cache-Control, Vary, Cache-Tags) and IRI cache purging
│   ├── veyrheim-test/      # In-process TestClient, JSON-LD/Hydra/Schema assertions, InMemoryStore and StaticFixtureProvider fakes
│   └── veyrheim-cli/       # 41-command CLI console (publish = false, distributed as prebuilt binaries)
├── examples/
│   ├── bookstore/          # Multi-driver reference API (.env + SQLite, PostgreSQL, and MySQL tests, non-SQL FeaturedQuote, JWT, HTTP caching)
│   └── korsholm-api/       # End-to-end clothing e-commerce API (14 resources, Argon2id + JWT auth, transactional checkout, promo codes, customized OpenAPI 3.1)
├── compose.yaml            # Local PostgreSQL 17 and MySQL 8.4 containers for multi-database tests
└── docs/
    └── adr/                # Architecture Decision Records (ADRs 0001 to 0008)
```

## Documentation and ADRs

- [Framework documentation (`veyrheim.dev`)](https://veyrheim.dev) (source in [Veyrheim/docs](https://github.com/Veyrheim/docs))
- [Architecture Decision Records](docs/adr/README.md)
  - [ADR 0001: Core Architecture](docs/adr/0001-architecture.md)
  - [ADR 0002: Content Negotiation and JSON-LD `@context`](docs/adr/0002-content-negotiation-and-jsonld.md)
  - [ADR 0003: Validation Engine (`garde` vs `validator`)](docs/adr/0003-validation-crate.md)
  - [ADR 0004: Data Layer Design](docs/adr/0004-data-layer.md)
  - [ADR 0005: Extensibility and Security Architecture](docs/adr/0005-extensibility-and-security.md)
  - [ADR 0006: HTTP Caching Architecture](docs/adr/0006-http-caching.md)
  - [ADR 0007: CLI console, `AppManifest` introspection, SQL migrations, and interactive makers](docs/adr/0007-cli-console-and-migrations.md)
  - [ADR 0008: `ApiDto`, OpenAPI 3.1 Customization, Generic ORM Handlers, and 3-File Resource Slices](docs/adr/0008-apidto-openapi-and-orm-handlers.md)
- [Brand and design system (`Veyrheim/brand`)](https://github.com/Veyrheim/brand)

## Capabilities

- **Contracts and code generation.** `#[derive(ApiResource)]`, `#[derive(ApiDto)]`, `#[provider]`, and `#[processor]` macros with fail-fast `App::build()` dependency validation, typed read/write/patch DTOs, named serialization groups, name converters (`camelCase` and `snake_case`), zero-config enum resources, custom operations with validated typed `input` and `output` DTOs, doc-comment descriptions, property `example` attributes, and opt-in resource auto-discovery.
- **Data layer and querying.** Exhaustive `{Resource}Filterable` enums, generic `OrmProvider<R>` and `OrmProcessor<R>` handlers backed by `OrmResource`/`OrmMutableResource`, `veyrheim::orm::connect()`, typed `DbErr::sql_err()` HTTP `409`/`422` mapping, `veyrheim-orm` query helpers (`apply_filters`, `apply_order`, `paginate`, `paginate_cursor`, `ensure_iri_exists`), numbered/partial/cursor pagination, `Iri<T>` and `Embedded<T>` relations with `max_depth`, typed subresources, `PUT` and RFC 7396 `PATCH`, and per-operation validation groups.
- **Hypermedia and API docs.** Strict `application/ld+json` negotiation, Hydra Entrypoint (`/`), standalone `/contexts/*` documents, `hydra:ApiDocumentation` (`/docs.jsonld`), RFC 8288 Hydra `Link` headers, `hydra:view` and `hydra:search`, operation overrides (`status`, `deprecated`, `sunset`, `tag`), customer-ready OpenAPI 3.1 (`servers`, `tags`, `contact`, `license`, auto security requirements, `App::customize_openapi`), JSON Schema Draft 2020-12 (`/schemas/{ShortName}.json`), and built-in Swagger UI, ReDoc, and customizable Scalar routes (`App::scalar_html`).
- **Security and extensibility.** Compile-time `SecurityExpr` rules, typed guards (`security_fn`, `security_post_denormalize_fn`), property-level field redaction, `SecurityVoter`, pluggable `Authenticator`, `LifecycleHook` stages (`PreRead` to `PostProcess`), `App::decorate_*` provider and processor decoration, and async `messenger` dispatch (`202 Accepted`).
- **HTTP caching and invalidation.** `veyrheim-cache`, `#[api(cache(...))]`, strong SHA-256 `ETag`, conditional `If-None-Match` returning `304 Not Modified`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`, and IRI-based purging (`CachePurger`, `VarnishBanPurger`, `InMemoryCachePurger`).
- **Testing, CLI, and benchmarks.** `veyrheim-test` (`TestClient`, JSON-LD, Hydra, and JSON Schema Draft 2020-12 assertions, `InMemoryStore`, `StaticFixtureProvider`), 41-command `veyrheim-cli` console (`new`, `serve`, 3-file `make:resource`, `make:*`, `route:list`, `migrations:*`, `generate:ts`), `bookstore` and `korsholm-api` workspace examples, and Criterion HTTP overhead benchmarks (`make bench`).

## Development

Requires Rust 1.94+. Run `make help` to list all targets, including `fmt`, `install-cli`, `release`, and `clean`:

```bash
make dev                  # Run the seeded bookstore dev server with hot reload
make cli ARGS="list"      # Run the workspace veyrheim CLI
make lint                 # Check rustfmt, Clippy (-D warnings), and strict rustdoc
make test                 # Run workspace tests with --all-features and --no-default-features
make test-db              # Run workspace tests including PostgreSQL and MySQL suites
make bench                # Run Criterion HTTP overhead benchmarks
make ci                   # Run lint and test
make release-check        # Verify crate metadata, publish order, packaging, and workflows
```

To run the PostgreSQL 17 and MySQL 8.4 integration suites locally against `compose.yaml`:

```bash
docker compose up -d --wait
make test-db
docker compose down -v
```

## Releases

Framework crates and `veyrheim-cli` release on independent tags. Pass `DRY_RUN=1` to preview a release without changing files or git state:

```bash
# Bump the 9 publishable crates and create annotated tag vX.Y.Z
make release TARGET=crates VERSION=X.Y.Z

# Bump crates/veyrheim-cli/Cargo.toml and create annotated tag cli-vX.Y.Z
make release TARGET=cli VERSION=X.Y.Z
```

Pushing a release tag runs the matching GitHub Actions workflow:

- `vX.Y.Z` runs `.github/workflows/release-crates.yml`. The workflow verifies the workspace, publishes the 9 framework crates to crates.io in dependency order, and creates a GitHub Release.
- `cli-vX.Y.Z` runs `.github/workflows/release-cli.yml`. The workflow builds prebuilt `veyrheim` binaries for Linux, macOS, and Windows and publishes them with `SHA256SUMS.txt` and `install.sh` on a GitHub Release.

## Contributing and security

- Read the [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md) before opening a pull request.
- Report security vulnerabilities privately using the [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md).
- Participation follows the [Code of Conduct](https://github.com/Veyrheim/.github/blob/main/CODE_OF_CONDUCT.md).

## License

Licensed under the [MIT License](LICENSE.md).

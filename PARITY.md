# API Platform (v4.2+) Feature Parity Matrix

Tracks every feature in scope for **Veyrheim**, its PHP API Platform equivalent, current status, owning crate(s), test coverage links, and implementation notes.

**Status legend:** `todo` | `partial` | `done` | `won't-do`

---

## Resources & Operations

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| `Get` item operation | `new Get()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| `GetCollection` operation | `new GetCollection()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| `Post` operation | `new Post()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; returns `201` + `Location` / `Content-Location` |
| `Put` operation | `new Put()` | todo | `veyrheim-macros`, `veyrheim-axum` | — | Phase 2; full replacement of writable fields |
| `Patch` (`application/merge-patch+json`) | `new Patch()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs), [patch.rs](crates/veyrheim-core/src/patch.rs) | Phase 1; RFC 7396 via typed `PatchField<T>` |
| `Delete` operation | `new Delete()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; returns `204 No Content` |
| Custom operations (provider/processor + optional custom handler) | `new HttpOperation(...)` / custom controller | todo | `veyrheim-macros`, `veyrheim-axum` | — | Phase 4 |
| URI templates, multiple identifiers, composite keys, typed URI variables | `uriTemplate`, `uriVariables` | partial | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [resource.rs](crates/veyrheim-core/src/resource.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Single typed `SingleId<Id>` done in Phase 1; composite keys & custom templates in Phase 2 |
| Subresources / links (e.g. `/authors/{id}/books`) | `#[ApiResource(uriTemplate: ..., uriVariables: [new Link(...)])]` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | — | Phase 2; typed URI variables passed to provider |
| Per-operation input/output DTOs (`input = ...`, `output = ...`) | `input: CreateBookDto::class`, `output: ...` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | — | Phase 4; `Processor<R, Input, Output>` trait already prepared in Phase 1 |
| Enum resources & read-only resources | Enum `#[ApiResource]` / GET-only operations | todo | `veyrheim-macros`, `veyrheim-jsonld` | — | Phase 2 / 4 |
| Operation-level overrides (status codes, deprecation, `Sunset` header) | `status`, `deprecationReason`, `sunset` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | — | Phase 2 / 3 |

## State Providers & Processors

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Per-operation `provider` / `processor` declaration + compile-time checks | `new Get(provider: ...)`, `new Post(processor: ...)` | done | `veyrheim-macros` | [macro_ui.rs](crates/veyrheim/tests/macro_ui.rs) | Phase 1; 14 `trybuild` tests covering missing/forbidden/wrong-trait/unknown attrs |
| Resource-level `provider` / `processor` shorthand (overridden per operation) | `#[ApiResource(provider: ..., processor: ...)]` | todo | `veyrheim-macros` | — | Phase 4 |
| `ItemProvider`, `CollectionProvider`, `Processor` traits + typed contexts | `ProviderInterface`, `ProcessorInterface` | partial | `veyrheim-core` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 core traits, `previous_data`, URI vars, pagination, principal, op metadata done; typed filters & order added in Phase 2 |
| Provider/processor instance registry with fail-fast `App::build()` | Symfony DI container wiring | done | `veyrheim-core`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Phase 1; aggregates all missing registrations before failing |
| Provider/processor decoration without changing resource declaration | Symfony service decoration (`#[AsDecorator]`) | todo | `veyrheim-core`, `veyrheim-axum` | — | Phase 4; both static wrappers and runtime `App::decorate_*` |
| `veyrheim-seaorm` helpers (`apply_filters`, `apply_order`, `paginate`, IRI resolution, `DbErr` conversion) | Doctrine ORM state providers/processors (idiomatic helper alternative) | partial | `veyrheim-seaorm` | [paginate_sqlite.rs](crates/veyrheim-seaorm/tests/paginate_sqlite.rs), [error.rs](crates/veyrheim-seaorm/src/error.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 (`paginate`, `db_err_to_api_error`, `SeaOrmResultExt`) done; filters, order, IRI helpers in Phase 2 |
| Non-SQL provider example (in-memory / HTTP data source) | Custom `ProviderInterface` | todo | `examples/bookstore` | — | Phase 4 |
| Explicit registration by default; optional `inventory` auto-discovery | Auto-discovered resource classes | partial | `veyrheim-core`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Explicit registration done in Phase 1; optional `auto-discovery` feature in Phase 4 |
| In-memory provider/processor fakes | Test doubles / in-memory state | todo | `veyrheim-test` | — | Phase 6 |

## Serialization (JSON-LD)

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Normalization / denormalization groups as typed generated DTOs | `normalizationContext` / `denormalizationContext` groups | partial | `veyrheim-macros`, `veyrheim-core` | [pass_basic.rs](crates/veyrheim/tests/ui/pass_basic.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Phase 1 generates typed `{Resource}Read`, `{Resource}Write`, `{Resource}Patch`; named group sets in Phase 2 |
| `@context` generation (inline or `/contexts/{ShortName}`), `@id`, `@type` | JSON-LD `ItemNormalizer` + `ContextBuilder` | partial | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 item/collection envelopes + external/inline `@context` done; `/contexts/{ShortName}` route in Phase 3 |
| Custom JSON-LD types & property IRIs (e.g. `https://schema.org/...`) | `types: [...]`, `#[ApiProperty(iris: [...])]` | partial | `veyrheim-macros`, `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | `types = [...]` and `iri = "..."` parsed & emitted in Phase 1; `/contexts/{ShortName}` & Hydra docs in Phase 3 |
| Relations as IRIs (`Iri<T>`) | IRI relation normalization | todo | `veyrheim-core`, `veyrheim-jsonld` | — | Phase 2 |
| Relations as embedded resources (`Embedded<T>`) with max-depth control | Nested normalization + `#[MaxDepth]` | todo | `veyrheim-core`, `veyrheim-jsonld` | — | Phase 2; loading stays in providers |
| IRIs in write payloads parsed & route-validated (`400` on malformed/foreign IRI) | `IriConverterInterface` denormalization | todo | `veyrheim-core`, `veyrheim-jsonld` | — | Phase 2; existence checks run in processors via helpers |
| Name converters (`camelCase`, `snake_case`) | Symfony `NameConverterInterface` | todo | `veyrheim-macros`, `veyrheim-core` | — | Phase 2 |
| Read-only / write-only / required / nullable properties | `#[ApiProperty(readable:, writable:, required:)]` | done | `veyrheim-macros`, `veyrheim-core`, `veyrheim-openapi` | [pass_basic.rs](crates/veyrheim/tests/ui/pass_basic.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [openapi_snapshot.rs](crates/veyrheim-openapi/tests/openapi_snapshot.rs) | Phase 1 (`read`, `write`, `required`, `nullable` + `Option<T>` detection) |
| Property-level security (hide fields based on user) | `#[ApiProperty(security: ...)]` | todo | `veyrheim-macros`, `veyrheim-axum`, `veyrheim-jsonld` | — | Phase 4 |

## Content Negotiation

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Responses strictly in `application/ld+json`; `406 Not Acceptable` otherwise | Content negotiation listener | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; RFC 9110 `q`-value negotiation (ADR 0002) |
| Request `Content-Type` (`application/ld+json` for POST/PUT, `application/merge-patch+json` for PATCH); `415` otherwise | Request format negotiation | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; ADR 0002 |
| Optional `application/json` compatibility alias (still JSON-LD payloads) | Format alias config | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Phase 1; strict by default, opt-in via `.allow_json_media_type_alias(true)` (ADR 0002) |

## Hydra

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Entrypoint at `/` | `EntrypointAction` | todo | `veyrheim-jsonld`, `veyrheim-axum` | — | Phase 3 |
| `hydra:Collection` (`hydra:member`, `hydra:totalItems`) | `CollectionNormalizer` | done | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| `hydra:view` (`first`, `last`, `previous`, `next`) | `PartialCollectionViewNormalizer` | partial | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Numbered/partial/cursor views serialized in Phase 1; filter query preservation in Phase 2 |
| `hydra:search` (`hydra:IriTemplate` built from declared filters) | `CollectionFiltersNormalizer` | todo | `veyrheim-jsonld` | — | Phase 2 |
| Hydra API documentation at `/docs.jsonld` (`hydra:ApiDocumentation`) | `DocumentationAction` (`Hydra`) | todo | `veyrheim-jsonld`, `veyrheim-axum` | — | Phase 3 |
| `Link` header (`rel="http://www.w3.org/ns/hydra/core#apiDocumentation"`) | `AddLinkHeaderListener` | todo | `veyrheim-axum` | — | Phase 3 |

## Filters, Sorting & Pagination

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Search filter (`exact`, `partial`, `start`, `end`, `word_start`, case-insensitive option) | `SearchFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Order filter / default ordering | `OrderFilter`, `order: [...]` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Range filter (`gt`, `gte`, `lt`, `lte`, `between`) | `RangeFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Date filter (with null handling) | `DateFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Boolean filter | `BooleanFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Numeric filter | `NumericFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Exists filter (`exists[field]=true/false`) | `ExistsFilter` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | — | Phase 2 |
| Property filter (sparse fieldsets) | `PropertyFilter` | todo | `veyrheim-core`, `veyrheim-jsonld` | — | Phase 2 |
| Custom filters via `Filter` trait | `FilterInterface` | todo | `veyrheim-core`, `veyrheim-macros` | — | Phase 2 |
| Filters on related properties (`author.name`) | Nested property filters | todo | `veyrheim-core`, `veyrheim-macros` | — | Phase 2; typed filter values exposed to providers |
| Generated `{Resource}Filterable` enum for exhaustive provider mapping | Idiomatic Rust alternative to Doctrine column reflection | todo | `veyrheim-macros`, `veyrheim-core` | — | Phase 2; compile-time safety without entity leakage |
| Page-based pagination | `PaginatorInterface` | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm` | [pagination.rs](crates/veyrheim-core/src/pagination.rs), [paginate_sqlite.rs](crates/veyrheim-seaorm/tests/paginate_sqlite.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Partial pagination (no count query) | `paginationPartial: true` | partial | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm` | [pagination.rs](crates/veyrheim-core/src/pagination.rs) | `Page::partial` & `hydra:view` implemented; query toggle & SeaORM helper in Phase 2 |
| Cursor pagination | Cursor pagination | partial | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm` | [pagination.rs](crates/veyrheim-core/src/pagination.rs) | `Page::cursor` & `hydra:view` implemented; cursor query parsing & SeaORM helper in Phase 2 |
| Client-controlled items per page with max limit | `paginationClientItemsPerPage`, `paginationMaximumItemsPerPage` | done | `veyrheim-core`, `veyrheim-axum` | [pagination.rs](crates/veyrheim-core/src/pagination.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Invalid filter / pagination values rejected with `400` Hydra error before provider runs | Query parameter validation | partial | `veyrheim-axum`, `veyrheim-jsonld` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Pagination validation done in Phase 1; filter validation added in Phase 2 |

## Validation & Errors

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Post-denormalization validation with per-operation validation groups | Symfony Validator + `validationContext` groups | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | — | Phase 2 (`garde`, ADR 0003) |
| Hydra errors (`@type: hydra:Error`) with RFC 9457 fields (`title`, `detail`, `status`, `type`) | `ErrorNormalizer` (Hydra + RFC 7807/9457) | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Constraint violation lists (`ConstraintViolation`, `violations[].{propertyPath, message}`) | `ConstraintViolationListNormalizer` | partial | `veyrheim-core`, `veyrheim-jsonld` | [error.rs](crates/veyrheim-core/src/error.rs), [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs) | Phase 1 data model & JSON-LD serializer done; validation pipeline integration in Phase 2 |
| `ApiError` conversions + custom domain errors with status codes | Exception-to-status mapping | done | `veyrheim-core`, `veyrheim-seaorm`, `veyrheim-axum` | [error.rs](crates/veyrheim-core/src/error.rs), [error.rs](crates/veyrheim-seaorm/src/error.rs) | Phase 1 |

## Security

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Per-resource & per-operation security rules | `security: "is_granted(...)"` | todo | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | — | Phase 4 (dedicated ADR) |
| `security_post_denormalize` with access to `previous_data` | `securityPostDenormalize` | todo | `veyrheim-core`, `veyrheim-axum` | — | Phase 4 |
| Voter-like trait for custom authorization | Symfony `VoterInterface` | todo | `veyrheim-core` | — | Phase 4 |
| Pluggable authentication + JWT example in bookstore | Symfony Security authenticator | todo | `veyrheim-core`, `veyrheim-axum`, `examples/bookstore` | — | Phase 4; `Principal` already plumbed in contexts |

## Documentation

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| OpenAPI 3.1 generation from compile-time metadata | `OpenApiFactory` | partial | `veyrheim-openapi` | [openapi_snapshot.rs](crates/veyrheim-openapi/tests/openapi_snapshot.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 basic paths, parameters, and JSON-LD schemas done; filters, security schemes, and examples in Phase 3 |
| JSON Schema output | `SchemaFactory` | todo | `veyrheim-openapi` | — | Phase 3 |
| Swagger UI served by framework | Built-in Swagger UI | done | `veyrheim-openapi`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 (`utoipa-swagger-ui` vendored) |
| ReDoc & Scalar served by framework | Built-in ReDoc / Scalar UI | todo | `veyrheim-openapi`, `veyrheim-axum` | — | Phase 3 |

## Real-Time & Caching

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Mercure publishing of JSON-LD payloads on create/update/delete | `mercure: true` | todo | `veyrheim-mercure` | — | Phase 5; implemented as a `Processor` decorator |
| HTTP caching (`ETag`, `Last-Modified`, `Cache-Control`, `Vary`) | `cacheHeaders` | todo | `veyrheim-cache`, `veyrheim-axum` | — | Phase 5 |
| Cache invalidation by IRI / tag | Varnish / Souin purger (`PurgerInterface`) | todo | `veyrheim-cache` | — | Phase 5 |

## Extensibility

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Lifecycle hooks / events (`pre_read`, `post_read`, `pre_deserialize`, `pre_validate`, `pre_process`, `post_process`) | Symfony Kernel / API Platform event priorities | todo | `veyrheim-core`, `veyrheim-axum` | — | Phase 4 |
| Async processing hook (message-queue friendly processors) | Symfony Messenger `messenger: true` | todo | `veyrheim-core`, `veyrheim-axum` | — | Phase 4 |

## Tooling

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Test client + JSON-LD/Hydra assertions (`assert_json_contains`, `assert_matches_resource_schema`, collection assertions) | `ApiTestCase` | todo | `veyrheim-test` | — | Phase 6 |
| CLI project scaffolding (`veyrheim new`) | API Platform distribution installer | todo | `veyrheim-cli` | — | Phase 6 |
| CLI resource + provider/processor generator (`veyrheim make:resource`) | MakerBundle | todo | `veyrheim-cli` | — | Phase 6; optional SeaORM skeleton mode |
| TypeScript type & client generation from OpenAPI | API Platform Client Generator | todo | `veyrheim-cli` | — | Phase 6 |
| mdBook user guide & benchmark suite vs hand-written Axum | API Platform docs | partial | `docs/guide` | — | Quickstart chapter added in Phase 1; expanded each phase; benchmarks in Phase 6 |

---

## Won't-Do / Out of Scope

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| GraphQL endpoint & schema generation | API Platform GraphQL | won't-do | — | — | Out of scope: Veyrheim targets JSON-LD / Hydra REST APIs exclusively |
| gRPC transport | — | won't-do | — | — | Out of scope for now |
| Non-JSON-LD formats (JSON:API, HAL, plain JSON, CSV, XML, YAML) | Multi-format `EncoderInterface` | won't-do | — | — | Fixed scope decision: JSON-LD + Hydra is the sole wire format |
| Entity-as-resource mode & implicit ORM / object-mapper attributes | Doctrine `#[ApiResource]` on Entity / `ObjectMapper` | won't-do | — | — | Fixed architectural decision: resources are pure API contracts; mapping lives explicitly in providers and processors |
| Multipart file uploads | `VichUploaderBundle` / multipart decoder | won't-do | — | — | Deferred out of current scope (may be revisited post-v1) |
| React Admin UI | API Platform Admin | won't-do | — | — | Out of scope for a Rust backend framework |
| Elasticsearch provider | `Elasticsearch` bridge | won't-do | — | — | Out of scope: users can implement `CollectionProvider` directly over any search client |
| MongoDB ODM integration | Doctrine MongoDB ODM | won't-do | — | — | Out of scope: users can write providers/processors against the `mongodb` driver |
| Laravel integration | API Platform Laravel | won't-do | — | — | PHP/Laravel-specific |

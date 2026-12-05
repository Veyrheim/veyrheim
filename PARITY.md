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
| `Put` operation | `new Put()` | done | `veyrheim-macros`, `veyrheim-axum` | [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs), [fail_put_missing_provider.rs](crates/veyrheim/tests/ui/fail_put_missing_provider.rs) | Phase 2; full replacement of writable fields preserving non-writable fields |
| `Patch` (`application/merge-patch+json`) | `new Patch()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs), [patch.rs](crates/veyrheim-core/src/patch.rs) | Phase 1; RFC 7396 via typed `PatchField<T>` |
| `Delete` operation | `new Delete()` | done | `veyrheim-macros`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; returns `204 No Content` |
| Custom operations (provider/processor + optional custom handler) | `new HttpOperation(...)` / custom controller | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum`, `veyrheim-openapi` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [phase4_http.rs](examples/bookstore/tests/phase4_http.rs), [pass_phase4_extensibility.rs](crates/veyrheim/tests/ui/pass_phase4_extensibility.rs) | Phase 4; `custom(name, method, path, provider, processor, input, output, security, status)` |
| URI templates, multiple identifiers, composite keys, typed URI variables | `uriTemplate`, `uriVariables` | partial | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [resource.rs](crates/veyrheim-core/src/resource.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | `SingleId<Id>` (incl. UUID v7) and multi-variable subresource `UriVariables` done; composite primary keys planned |
| Subresources / links (e.g. `/authors/{id}/books`) | `#[ApiResource(uriTemplate: ..., uriVariables: [new Link(...)])]` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum`, `veyrheim-openapi` | [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs), [pass_phase2_full.rs](crates/veyrheim/tests/ui/pass_phase2_full.rs) | Phase 2; typed URI variables generated & passed to `CollectionProvider<R, Vars>` |
| Per-operation input/output DTOs (`input = ...`, `output = ...`) | `input: CreateBookDto::class`, `output: ...` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum`, `veyrheim-jsonld` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [phase4_http.rs](examples/bookstore/tests/phase4_http.rs) | Phase 4; verified against `Processor<R, Input, Output>` via typed adapters |
| Enum resources & read-only resources | Enum `#[ApiResource]` / GET-only operations | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [phase4_http.rs](examples/bookstore/tests/phase4_http.rs), [pass_phase4_extensibility.rs](crates/veyrheim/tests/ui/pass_phase4_extensibility.rs) | Phase 4; zero-config unit-variant enum resources (`GET /{path}`, `GET /{path}/{id}`) + read-only GET resources |
| Operation-level overrides (status codes, deprecation, `Sunset` header) | `status`, `deprecationReason`, `sunset` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum`, `veyrheim-jsonld`, `veyrheim-openapi` | [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [pass_phase3_overrides.rs](crates/veyrheim/tests/ui/pass_phase3_overrides.rs), [fail_invalid_status_code.rs](crates/veyrheim/tests/ui/fail_invalid_status_code.rs), [openapi_snapshot.rs](crates/veyrheim-openapi/tests/openapi_snapshot.rs) | Phase 3; emits custom HTTP status, `Deprecation: true`, `Sunset`, `owl:deprecated`, and OpenAPI `deprecated` |

## State Providers & Processors

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Per-operation `provider` / `processor` declaration + compile-time checks | `new Get(provider: ...)`, `new Post(processor: ...)` | done | `veyrheim-macros` | [macro_ui.rs](crates/veyrheim/tests/macro_ui.rs), [state_di.rs](crates/veyrheim-axum/tests/state_di.rs) | Phase 1–4; 24 `trybuild` UI tests + `#[provider(...)]` / `#[processor(...)]` impl macros |
| Resource-level `provider` / `processor` shorthand (overridden per operation) | `#[ApiResource(provider: ..., processor: ...)]` | done | `veyrheim-macros` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [pass_phase4_extensibility.rs](crates/veyrheim/tests/ui/pass_phase4_extensibility.rs) | Phase 4; bare ops inherit resource defaults and per-op declarations override |
| `ItemProvider`, `CollectionProvider`, `Processor` traits + typed contexts | `ProviderInterface`, `ProcessorInterface` | done | `veyrheim-core` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Typed `previous_data`, URI vars, filters, order, pagination, principal, op metadata |
| Provider/processor instance registry with fail-fast `App::build()` | Symfony DI container wiring | done | `veyrheim-core`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [state_di.rs](crates/veyrheim-axum/tests/state_di.rs) | Aggregates all missing bindings and missing `App::state(...)` dependencies before failing |
| Provider/processor decoration without changing resource declaration | Symfony service decoration (`#[AsDecorator]`) | done | `veyrheim-axum` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs) | Phase 4; static wrappers + runtime `App::decorate_{item_provider,collection_provider,processor}` |
| `veyrheim-seaorm` helpers (`apply_filters`, `apply_order`, `paginate`, `paginate_cursor`, `ensure_iri_exists`, `DbErr` conversion) | Doctrine ORM state providers/processors (idiomatic helper alternative) | done | `veyrheim-seaorm` | [paginate_sqlite.rs](crates/veyrheim-seaorm/tests/paginate_sqlite.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 & Phase 2 complete |
| Non-SQL provider example (in-memory / HTTP data source) | Custom `ProviderInterface` | done | `examples/bookstore` | [phase4_http.rs](examples/bookstore/tests/phase4_http.rs) | Phase 4; `FeaturedQuote` (`/quotes`) backed by zero-SQL in-memory providers |
| Explicit registration by default; optional `inventory` auto-discovery | Auto-discovered resource classes | done | `veyrheim-core`, `veyrheim-axum`, `veyrheim` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [auto_discovery.rs](crates/veyrheim/tests/auto_discovery.rs) | Phase 4; explicit `.resource::<R>()` default + opt-in `auto-discovery` feature (`App::discover_resources()`) |
| In-memory provider/processor fakes | Test doubles / in-memory state | todo | `veyrheim-test` | — | Phase 6 |

## Serialization (JSON-LD)

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Normalization / denormalization groups as typed generated DTOs | `normalizationContext` / `denormalizationContext` groups | done | `veyrheim-macros`, `veyrheim-core`, `veyrheim-axum` | [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [pass_basic.rs](crates/veyrheim/tests/ui/pass_basic.rs) | Default `read`/`write` DTOs + named `groups(read = [...], write = [...])` with per-operation typed DTOs |
| `@context` generation (inline or `/contexts/{ShortName}`), `@id`, `@type` | JSON-LD `ItemNormalizer` + `ContextBuilder` | done | `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [hydra_docs_snapshots.rs](crates/veyrheim-jsonld/tests/hydra_docs_snapshots.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1–3; serves `/contexts/{ShortName}`, `/contexts/Entrypoint`, `/contexts/Error`, and `/contexts/ConstraintViolation` |
| Custom JSON-LD types & property IRIs (e.g. `https://schema.org/...`) | `types: [...]`, `#[ApiProperty(iris: [...])]` | done | `veyrheim-macros`, `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [hydra_docs_snapshots.rs](crates/veyrheim-jsonld/tests/hydra_docs_snapshots.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1–3; reflected in item envelopes, `/contexts/{ShortName}` (with `@type: @id` on `Iri<T>`), `/docs.jsonld`, and JSON Schema |
| Relations as IRIs (`Iri<T>`) | IRI relation normalization | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-openapi` | [relation.rs](crates/veyrheim-core/src/relation.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Relations as embedded resources (`Embedded<T>`) with max-depth control | Nested normalization + `#[MaxDepth]` | done | `veyrheim-core`, `veyrheim-jsonld` | [relation.rs](crates/veyrheim-core/src/relation.rs), [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; loading stays in providers; deeper objects compact to `@id` |
| IRIs in write payloads parsed & route-validated (`400` on malformed/foreign IRI) | `IriConverterInterface` denormalization | done | `veyrheim-core`, `veyrheim-axum`, `veyrheim-seaorm` | [relation.rs](crates/veyrheim-core/src/relation.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; existence checked explicitly via `ensure_iri_exists` in processors (`422`) |
| Name converters (`camelCase`, `snake_case`) | Symfony `NameConverterInterface` | done | `veyrheim-macros`, `veyrheim-core` | [pass_phase2_full.rs](crates/veyrheim/tests/ui/pass_phase2_full.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Applied uniformly to DTOs, metadata, filters, order, OpenAPI, and validation `propertyPath` |
| Read-only / write-only / required / nullable properties | `#[ApiProperty(readable:, writable:, required:)]` | done | `veyrheim-macros`, `veyrheim-core`, `veyrheim-openapi` | [pass_basic.rs](crates/veyrheim/tests/ui/pass_basic.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [openapi_snapshot.rs](crates/veyrheim-openapi/tests/openapi_snapshot.rs) | Phase 1 & 2 |
| Property-level security (hide fields based on user) | `#[ApiProperty(security: ...)]` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [phase4_http.rs](examples/bookstore/tests/phase4_http.rs) | Phase 4; redacts unauthorized fields on both item and collection responses |

## Content Negotiation

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Responses strictly in `application/ld+json`; `406 Not Acceptable` otherwise | Content negotiation listener | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1; RFC 9110 `q`-value negotiation (ADR 0002) |
| Request `Content-Type` (`application/ld+json` for POST/PUT, `application/merge-patch+json` for PATCH); `415` otherwise | Request format negotiation | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 & 2 (ADR 0002) |
| Optional `application/json` compatibility alias (still JSON-LD payloads) | Format alias config | done | `veyrheim-axum` | [negotiation.rs](crates/veyrheim-axum/src/negotiation.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs) | Strict by default, opt-in via `.allow_json_media_type_alias(true)` (ADR 0002) |

## Hydra

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Entrypoint at `/` | `EntrypointAction` | done | `veyrheim-jsonld`, `veyrheim-axum` | [hydra_docs_snapshots.rs](crates/veyrheim-jsonld/tests/hydra_docs_snapshots.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 3; configurable via `App::entrypoint_path` / `App::disable_entrypoint` |
| `hydra:Collection` (`hydra:member`, `hydra:totalItems`) | `CollectionNormalizer` | done | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| `hydra:view` (`first`, `last`, `previous`, `next`) | `PartialCollectionViewNormalizer` | done | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; preserves active filters, order, and `itemsPerPage` across numbered, partial, and cursor views |
| `hydra:search` (`hydra:IriTemplate` built from declared filters) | `CollectionFiltersNormalizer` | done | `veyrheim-jsonld` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Hydra API documentation at `/docs.jsonld` (`hydra:ApiDocumentation`) | `DocumentationAction` (`Hydra`) | done | `veyrheim-jsonld`, `veyrheim-axum` | [hydra_docs_snapshots.rs](crates/veyrheim-jsonld/tests/hydra_docs_snapshots.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 3; configurable via `App::hydra_docs_path` / `App::hydra_docs_info` |
| `Link` header (`rel="http://www.w3.org/ns/hydra/core#apiDocumentation"`) | `AddLinkHeaderListener` | done | `veyrheim-jsonld`, `veyrheim-axum` | [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 3; appended on all API, entrypoint, context, schema, and error responses |

## Filters, Sorting & Pagination

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Search filter (`exact`, `partial`, `start`, `end`, `word_start`, case-insensitive option) | `SearchFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Order filter / default ordering | `OrderFilter`, `order: [...]` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [fail_order_not_sortable.rs](crates/veyrheim/tests/ui/fail_order_not_sortable.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Range filter (`gt`, `gte`, `lt`, `lte`, `between`) | `RangeFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Date filter (with null handling) | `DateFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs) | Phase 2; supports `ExcludeNull`, `IncludeNullBefore`, `IncludeNullAfter` |
| Boolean filter | `BooleanFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs) | Phase 2 |
| Numeric filter | `NumericFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs) | Phase 2 |
| Exists filter (`exists[field]=true/false`) | `ExistsFilter` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [filter.rs](crates/veyrheim-core/src/filter.rs), [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Property filter (sparse fieldsets) | `PropertyFilter` | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Custom filters via `CustomFilter` trait | `FilterInterface` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs) | Phase 2 |
| Filters on related properties (`author.name`) | Nested property filters | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-seaorm` | [pass_phase2_full.rs](crates/veyrheim/tests/ui/pass_phase2_full.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; typed filter values + `{Resource}Filterable` variant |
| Generated `{Resource}Filterable` enum for exhaustive provider mapping | Idiomatic Rust alternative to Doctrine column reflection | done | `veyrheim-macros`, `veyrheim-core`, `veyrheim-seaorm` | [pass_phase2_full.rs](crates/veyrheim/tests/ui/pass_phase2_full.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; compile-time safety without entity leakage |
| Page-based pagination | `PaginatorInterface` | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm` | [pagination.rs](crates/veyrheim-core/src/pagination.rs), [paginate_sqlite.rs](crates/veyrheim-seaorm/tests/paginate_sqlite.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Partial pagination (no count query) | `paginationPartial: true` | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm`, `veyrheim-axum` | [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 |
| Cursor pagination | Cursor pagination | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-seaorm`, `veyrheim-axum` | [filters_and_pagination.rs](crates/veyrheim-seaorm/tests/filters_and_pagination.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs) | Phase 2; UUID v7 keyset cursors supported out of the box |
| Client-controlled items per page with max limit | `paginationClientItemsPerPage`, `paginationMaximumItemsPerPage` | done | `veyrheim-core`, `veyrheim-axum` | [pagination.rs](crates/veyrheim-core/src/pagination.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Invalid filter / pagination values rejected with `400` Hydra error before provider runs | Query parameter validation | done | `veyrheim-core`, `veyrheim-axum`, `veyrheim-jsonld` | [filter.rs](crates/veyrheim-core/src/filter.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs) | Phase 1 & 2 |

## Validation & Errors

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Post-denormalization validation with per-operation validation groups | Symfony Validator + `validationContext` groups | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [validation.rs](crates/veyrheim-core/src/validation.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2 (`garde`, ADR 0003); runs on `POST`, `PUT`, and `PATCH` before processor |
| Hydra errors (`@type: hydra:Error`) with RFC 9457 fields (`title`, `detail`, `status`, `type`) | `ErrorNormalizer` (Hydra + RFC 7807/9457) | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-axum` | [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 |
| Constraint violation lists (`ConstraintViolation`, `violations[].{propertyPath, message}`) | `ConstraintViolationListNormalizer` | done | `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-axum` | [error.rs](crates/veyrheim-core/src/error.rs), [snapshots.rs](crates/veyrheim-jsonld/tests/snapshots.rs), [phase2_pipeline.rs](crates/veyrheim-axum/tests/phase2_pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 2; remaps `propertyPath` through active name converter |
| `ApiError` conversions + custom domain errors with status codes | Exception-to-status mapping | done | `veyrheim-core`, `veyrheim-seaorm`, `veyrheim-axum` | [error.rs](crates/veyrheim-core/src/error.rs), [error.rs](crates/veyrheim-seaorm/src/error.rs) | Phase 1 |

## Security

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Per-resource & per-operation security rules | `security: "is_granted(...)"` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum`, `veyrheim-openapi` | [security.rs](crates/veyrheim-core/src/security.rs), [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [fail_invalid_security_expr.rs](crates/veyrheim/tests/ui/fail_invalid_security_expr.rs) | Phase 4 (ADR 0005); compile-time `SecurityExpr` + typed `security_fn` + `401`/`403` + `security_message` |
| `security_post_denormalize` with access to `previous_data` | `securityPostDenormalize` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs) | Phase 4; evaluates expression + typed `security_post_denormalize_fn` with both new `object` and `previous_data` |
| Voter-like trait for custom authorization | Symfony `VoterInterface` | done | `veyrheim-core`, `veyrheim-axum` | [security.rs](crates/veyrheim-core/src/security.rs), [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs) | Phase 4; `SecurityVoter` registered via `App::voter(...)` |
| Pluggable authentication + JWT example in bookstore | Symfony Security authenticator | done | `veyrheim-core`, `veyrheim-axum`, `examples/bookstore` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [phase4_http.rs](examples/bookstore/tests/phase4_http.rs) | Phase 4; `Authenticator` trait + HS256 `JwtAuthenticator` (`jsonwebtoken 12`) in bookstore |

## Documentation

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| OpenAPI 3.1 generation from compile-time metadata | `OpenApiFactory` | done | `veyrheim-openapi` | [openapi_snapshot.rs](crates/veyrheim-openapi/tests/openapi_snapshot.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1–3; Entrypoint, Hydra view/search/violation schemas, examples, `Deprecation`/`Sunset`, and security schemes |
| JSON Schema output | `SchemaFactory` | done | `veyrheim-openapi`, `veyrheim-axum` | [json_schema_snapshots.rs](crates/veyrheim-openapi/tests/json_schema_snapshots.rs), [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 3; Draft 2020-12 (`Item`, `Collection`, `Write`, `Patch`, errors) + `GET /schemas/{ShortName}.json` |
| Swagger UI served by framework | Built-in Swagger UI | done | `veyrheim-openapi`, `veyrheim-axum` | [pipeline.rs](crates/veyrheim-axum/tests/pipeline.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 1 (`utoipa-swagger-ui` vendored) |
| ReDoc & Scalar served by framework | Built-in ReDoc / Scalar UI | done | `veyrheim-openapi`, `veyrheim-axum` | [phase3_hydra_docs.rs](crates/veyrheim-axum/tests/phase3_hydra_docs.rs), [books_http.rs](examples/bookstore/tests/books_http.rs) | Phase 3 (`utoipa-redoc` 7.0 + `utoipa-scalar` 0.4) via `App::redoc` / `App::scalar` |

## Real-Time & Caching

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Mercure publishing of JSON-LD payloads on create/update/delete | `mercure: true` | done | `veyrheim-mercure`, `veyrheim-macros`, `veyrheim-axum` | [mercure_hub.rs](crates/veyrheim-mercure/tests/mercure_hub.rs), [phase5_mercure_cache.rs](crates/veyrheim-axum/tests/phase5_mercure_cache.rs), [phase5_http.rs](examples/bookstore/tests/phase5_http.rs) | Phase 5 (ADR 0006); `Processor` decorator + `#[api(mercure)]` + `Link: <hub>; rel="mercure"` + HS256 hub JWT |
| HTTP caching (`ETag`, `Last-Modified`, `Cache-Control`, `Vary`) | `cacheHeaders` | done | `veyrheim-cache`, `veyrheim-macros`, `veyrheim-axum` | [cache_and_purger.rs](crates/veyrheim-cache/tests/cache_and_purger.rs), [phase5_mercure_cache.rs](crates/veyrheim-axum/tests/phase5_mercure_cache.rs), [phase5_http.rs](examples/bookstore/tests/phase5_http.rs) | Phase 5 (ADR 0006); strong SHA-256 `ETag`, `If-None-Match` -> `304`, `Last-Modified`, `Cache-Control`, `Vary`, `Cache-Tags` |
| Cache invalidation by IRI / tag | Varnish / Souin purger (`PurgerInterface`) | done | `veyrheim-cache`, `veyrheim-axum` | [cache_and_purger.rs](crates/veyrheim-cache/tests/cache_and_purger.rs), [phase5_mercure_cache.rs](crates/veyrheim-axum/tests/phase5_mercure_cache.rs), [phase5_http.rs](examples/bookstore/tests/phase5_http.rs) | Phase 5; `CachePurger` trait, `VarnishBanPurger` (`BAN` + `ApiPlatform-Ban-Regex`), `InMemoryCachePurger`, and `App::cache_purger` |

## Extensibility

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Lifecycle hooks / events (`pre_read`, `post_read`, `pre_deserialize`, `pre_validate`, `pre_process`, `post_process`) | Symfony Kernel / API Platform event priorities | done | `veyrheim-core`, `veyrheim-axum` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs) | Phase 4; `LifecycleHook` trait + `HookStage` registered via `App::hook(...)` |
| Async processing hook (message-queue friendly processors) | Symfony Messenger `messenger: true` | done | `veyrheim-core`, `veyrheim-macros`, `veyrheim-axum` | [phase4_extensibility_security.rs](crates/veyrheim-axum/tests/phase4_extensibility_security.rs), [pass_phase4_extensibility.rs](crates/veyrheim/tests/ui/pass_phase4_extensibility.rs) | Phase 4; `messenger` operation flag (`202 Accepted`) + `AsyncMessage` / `MessageDispatcher` / `AsyncDispatchProcessor` |

## Tooling

| Feature | API Platform equivalent | Status | Crate | Tests | Notes |
| --- | --- | --- | --- | --- | --- |
| Test client + JSON-LD/Hydra assertions (`assert_json_contains`, `assert_matches_resource_schema`, collection assertions) | `ApiTestCase` | todo | `veyrheim-test` | — | Phase 6 |
| CLI project scaffolding (`veyrheim new`) | API Platform distribution installer | todo | `veyrheim-cli` | — | Phase 6 |
| CLI resource + provider/processor generator (`veyrheim make:resource`) | MakerBundle | todo | `veyrheim-cli` | — | Phase 6; optional SeaORM skeleton mode |
| TypeScript type & client generation from OpenAPI | API Platform Client Generator | todo | `veyrheim-cli` | — | Phase 6 |
| mdBook user guide & benchmark suite vs hand-written Axum | API Platform docs | partial | `docs/guide` | — | Quickstart, Data Layer, Hydra & Docs, Extensibility & Security, and Real-Time & Caching chapters written; benchmarks in Phase 6 |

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

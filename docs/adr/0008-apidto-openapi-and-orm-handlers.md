# ADR 0008: `ApiDto`, Customer-Ready OpenAPI 3.1 Customization, Generic ORM Handlers, and 3-File Resource Slices

- **Status:** Accepted
- **Date:** 2026-12-06
- **Scope:** `#[derive(ApiDto)]` with `DtoProbe` autoref detection, OpenAPI 3.1 specification customization and automatic operation security, generic `veyrheim-orm` providers/processors (`OrmResource`, `OrmMutableResource`, `OrmProvider<R>`, `OrmProcessor<R>`), database connection and constraint error mapping, and 3-file `veyrheim make:resource` slices.

---

## Context

Building a complete multi-resource e-commerce API (`examples/korsholm-api`) exposed three real developer-experience and contract gaps:

1. **Untyped custom operation schemas and validation.** Custom operations (`input = FooInput`, `output = FooOutput`) accepted plain Serde structs, so `veyrheim-openapi` had to fall back to generic `type: object` schemas and custom DTOs had to validate inputs manually inside processors.
2. **Incomplete customer-facing OpenAPI 3.1 output.** `OpenApiInfo` lacked `servers`, `tags`, `contact`, `license`, `terms_of_service`, and `external_docs`. Protected operations did not emit OpenAPI `security` requirements automatically, read-only resources emitted empty write/patch component schemas, doc comments and field examples were ignored, and apps could not post-process the generated `OpenApi` document or brand the Scalar page.
3. **Repetitive CRUD boilerplate.** Every SeaORM-backed resource required 5 boilerplate handler files (`provider/item.rs`, `provider/collection.rs`, `processor/create.rs`, `processor/update.rs`, `processor/delete.rs`) repeating identical `find_by_id`, `paginate`, `insert`, `update`, and `delete_by_id` glue even when no custom business logic was needed.

All solutions must preserve Veyrheim's four foundational pillars: pure API resource contracts with zero persistence attributes, explicit per-operation providers and processors, compile-time validation of bindings and filter columns, and non-breaking compatibility with existing plain Serde custom DTOs.

---

## Decisions

### 1. `#[derive(ApiDto)]` and `DtoProbe` autoref detection

- `veyrheim-core` introduces `DtoSchemaMetadata`, `SchemaFieldMetadata`, `ApiDto`, `OperationDtoSchemas`, and `DtoProbe<T>` (`crates/veyrheim-core/src/metadata.rs` and `crates/veyrheim-core/src/lib.rs`).
- `veyrheim-macros` provides `#[derive(ApiDto)]` (`crates/veyrheim-macros/src/dto_codegen.rs`), extracting field types, nullability, doc-comment descriptions, `#[api(example = "...")]` values, and optional `#[garde(...)]` validation rules.
- `#[derive(ApiResource)]` uses Rust autoref specialization through `DtoProbe` (`(&&DtoProbe::<T>::new()).schema()` and `.validate(&value, ctx)`) so:
  - Custom `input` / `output` types deriving `ApiDto` automatically register typed OpenAPI 3.1 component schemas and run `garde` validation (`422 ConstraintViolation`) before `Processor::process` executes.
  - Existing non-`ApiDto` Serde structs continue to compile with zero breaking changes.
- Custom `GET` and `DELETE` operations declaring `output = OutputDto` with `input = ()` skip request-body parsing while still emitting typed response schemas and JSON-LD wrapping.
- `#[derive(ApiResource)]` also extracts Rust doc comments as fallback resource/property descriptions when `description = "..."` is omitted, plus `#[api(tag = "...")]` on structs/operations and `#[api(example = "...")]` on properties.

### 2. Customer-ready OpenAPI 3.1 and `App::customize_openapi`

- `OpenApiInfo` in `crates/veyrheim-openapi/src/builder.rs` adds `.with_terms_of_service(...)`, `.with_contact(...)`, `.with_license(...)`, `.with_external_docs(...)`, `.with_server(...)`, `.with_tag(...)`, `.with_entrypoint()`, `.hide_entrypoint()`, and `.with_entrypoint_tag(...)`.
- OpenAPI 3.1 omits the Hydra Entrypoint operation (`GET /`) and `HydraEntrypoint` schema by default while keeping the runtime Hydra Entrypoint route active. Applications opt in with `OpenApiInfo::with_entrypoint()`, and calling `App::disable_entrypoint()` automatically hides the entrypoint in OpenAPI.
- Protected operations (any operation whose `SecurityExpr::requires_auth()` is `true`) automatically emit `security` requirements referencing all registered `OpenApiInfo` security schemes.
- Operations using `normalization_groups` or `denormalization_groups` emit dedicated group-scoped schemas (`{ShortName}.{group}.jsonld`, `{ShortName}Write.{group}`, `{ShortName}Patch.{group}`). Default write, patch, and collection schemas are omitted when no operation references them, eliminating empty component schemas on read-only and enum resources.
- `App` in `crates/veyrheim-http/src/app.rs` adds `App::customize_openapi(impl FnOnce(&mut OpenApi))` (applied before storing the OpenAPI document on both the router and `BuiltApp::manifest()`) and `App::scalar_html(impl Into<String>)` for custom Scalar branding. Swagger UI enables `persistAuthorization`, `filter`, and `tryItOutEnabled` by default.

### 3. Generic ORM handlers (`OrmProvider<R>` / `OrmProcessor<R>`), `connect()`, and typed `DbErr` mapping

- `veyrheim-orm` adds two explicit mapping traits implemented in each resource's `mapper/mod.rs` (`crates/veyrheim-orm/src/resource.rs`):
  - `OrmResource`: binds `Entity`, `FilterColumn`, exhaustive `column(prop: Self::Filterable)`, `from_model`, and optional `base_query(ctx: &CollectionContext<Self>)` for joins or collection-level scoping.
  - `OrmMutableResource`: binds `into_create_model` and `into_update_model`.
- Generic explicit handlers (`OrmProvider<R>`, `OrmProcessor<R>`, and split `OrmItemProvider<R>`, `OrmCollectionProvider<R>`, `OrmCreateProcessor<R>`, `OrmUpdateProcessor<R>`, `OrmDeleteProcessor<R>`) resolve `DatabaseConnection` from `App::state(db)` and execute standard CRUD without changing any resource contract or hiding persistence inside `#[derive(ApiResource)]`.
- **Security boundary on `base_query`.** `OrmResource::base_query` applies strictly to collection reads (`GET /collection`). Single-item operations load via `Entity::find_by_id` and must enforce item-level authorization via operation `security` expressions and a `SecurityVoter`, or a custom `ItemProvider`.
- `veyrheim::orm::connect()` and `validate_database_url()` (`crates/veyrheim-orm/src/connect.rs`) centralize file-backed SQLite, PostgreSQL, and MySQL connection setup, append `mode=rwc` on SQLite when omitted, normalize uppercase schemes and `mariadb://` to `mysql://`, reject `:memory:` SQLite, and redact URL credentials from unsupported-scheme error messages.
- `db_err_to_api_error()` (`crates/veyrheim-orm/src/error.rs`) checks SeaORM's typed `DbErr::sql_err()` first for unique and foreign-key conflicts (`409`), falls back to dialect text matching for `NOT NULL`/`CHECK` (`422`) and SQLite lock contention (`409`), and redacts raw SQL text from `500 Internal Server Error` responses.

### 4. Slim 3-file `veyrheim make:resource` slices

- `veyrheim make:resource` (`crates/veyrheim-cli/src/scaffold_resource.rs`) generates three Rust files per resource (`mod.rs`, `entity/mod.rs`, `mapper/mod.rs`) wired to `OrmProvider<R>` and `OrmProcessor<R>`, cutting standard CRUD files from 10 to 3 while preserving pure contracts and explicit handlers. In Create mode, `make:resource` also asks one yes/no question (default `Y`) to stage a dialect-accurate SQL migration (`migrations/<ts>_create_<plural>.sql`), a field-aware SQL seeder (`seeds/<ts>_<snake>.sql`), and an HTTP integration test (`tests/<snake>_http.rs`) into the same `FileEditPlan`. Callers can opt out individually via `--no-migration`, `--no-seeder`, and `--no-test`. Update mode and `make:entity` keep interactive follow-up prompts.
- Teams add custom `provider/` or `processor/` modules (via `make:provider` / `make:processor`) only when an operation needs custom queries, subresources, transactions, or business workflows, as demonstrated in `examples/korsholm-api/`.
- `veyrheim make:dto` derives `ApiDto` automatically, and `veyrheim new --veyrheim-path <path>` supports local workspace development against an unpublished framework checkout.

---

## Consequences

- Standard CRUD resources stay small and readable (`mod.rs`, `entity/mod.rs`, `mapper/mod.rs`) while keeping all compile-time filter, relation, and handler checks intact.
- OpenAPI 3.1 documents and generated TypeScript SDKs carry exact typed schemas, descriptions, examples, tags, servers, and bearer security requirements out of the box.
- Existing hand-written `ItemProvider`, `CollectionProvider`, `Processor`, and plain Serde DTO implementations remain fully compatible with zero breaking changes.

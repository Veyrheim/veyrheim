# Changelog

All notable changes to Veyrheim are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Framework crates are released under `vX.Y.Z` tags. The `veyrheim` CLI binary is released independently under `cli-vX.Y.Z` tags.

## [Unreleased]

## [cli-v0.8.0] - 2026-12-07

### CLI
- Upgraded `veyrheim new` to target `veyrheim 0.8` and scaffold a batteries-included DX starter by default (opt out with `--minimal`): `build.rs`, declarative `config/{veyrheim.toml,openapi.toml,api_description.md}` with `/api` prefix, root redirect to `/api/scalar`, Scalar + Swagger UI enabled by default, `/health`, `x-logo`, `x-tagGroups`, and `bearerAuth`; auto-discovered `src/audit_hook.rs`, `src/authenticator.rs`, `src/access_voter.rs`, and `src/status.rs`; a starter CRUD resource slice (`Item` or `--resource <Name>`) with a protected custom `#[api_dto]` action (`POST /api/.../{id}/rename`), SQL migration, and an end-to-end `tests/api_test.rs` suite covering CRUD, 422 validation, auth/voters, enum ETag `304`, `/health`, and OpenAPI 3.1.
- Updated `make:resource` to detect `[app].prefix` from `config/veyrheim.toml` when `--path` is omitted, and updated `make:resource`, `make:dto`, `make:authenticator`, `make:voter`, and `make:hook` templates to emit `#[api_resource]`, `#[api_dto]`, `#[authenticator]`, `#[voter]`, and `#[hook]`.
- Updated static AST scanners (`project_index`, `inspect`, `makers/updater`) to recognize `#[api_resource]` alongside `#[derive(ApiResource)]` and updated `wiring` to skip redundant `src/lib.rs` edits when `discover_modules!()` or `App::auto()` is in use.

## [v0.8.0] - 2026-12-07

### Framework
- Added `#[api_resource(...)]` and `#[api_dto(...)]` attribute macros that automatically derive `Debug`, `Clone`, `Default` (or `Copy`, `PartialEq`, `Eq` on enums), Serde traits on DTOs, and `garde::Validate` + `#[garde(allow_unvalidated)]` when `#[garde(...)]` rules are present, while supporting `orm` / `orm = "read"` shorthands, automatic `id` identifier inference, and default kebab-case plural paths (ADR 0010).
- Added interface-tagged service macros `#[authenticator(...)]`, `#[voter(...)]`, and `#[hook(...)]` (with optional `priority = <i32>`) with automatic `App::state(...)` dependency injection and `inventory`-based discovery, enabled `auto-discovery` by default, and added `App::discover()` with fail-fast `BuildError::MissingServiceState` and `BuildError::MultipleAuthenticators` diagnostics.
- Added `veyrheim::discover_modules!()` to scan `src/` at compile time and emit sorted `pub mod` declarations (paired with a 3-line `build.rs` `cargo:rerun-if-changed=src` watcher).
- Added the default-on `config` feature (`VeyrheimConfig`, `App::from_config`, `App::with_config`, `App::auto`) loading Symfony-style TOML files from `config/` (`veyrheim.toml`, split section files such as `openapi.toml`, environment overrides, and `veyrheim.local.toml`) with `${ENV}` / `${ENV:-default}` interpolation and `openapi.description_file` support.
- Added `OpenApiInfo::with_logo`, `OpenApiInfo::with_tag_group`, `App::health`, `App::root_redirect`, `App::bind_addr`, and `BuiltApp::serve` / `BuiltApp::serve_on` (running CLI hooks before serving Axum traffic).
- Refactored `examples/korsholm-api` to use `config/`, `discover_modules!()`, `App::auto()`, `#[api_resource]`, `#[api_dto]`, `#[authenticator]`, `#[voter]`, and `#[hook]`, deleting `src/openapi.rs` (237 lines).

## [cli-v0.7.0] - 2026-12-06

### CLI
- Updated `veyrheim new` templates to target `veyrheim 0.7` and added documentation UI selection via `--docs` (`swagger`, `scalar`, `redoc`, `all`, or `none`) or an interactive multi-select, defaulting to Swagger UI only (`features = ["openapi", "swagger-ui", "orm", "cache"]`).
- Changed `veyrheim serve` to treat `--host` and `--port` as optional overrides over `BIND_ADDR` from the process environment, `.env.local`, and `.env` (falling back to `127.0.0.1:3000` only when unset) and to reload `.env` on hot-reload restarts. Updated `veyrheim start` to preserve the unset host or port component from `BIND_ADDR`.
- Updated `veyrheim new` post-creation output and generated `README.md` to keep `Next steps` focused on startup commands (`cd`, optional `docker compose up -d --wait`, `cargo test`, `veyrheim serve`) and place generator commands (`make:resource`, `make:authenticator`, `make:voter`, `make:hook`, `list`) in a separate `Build your API` section without `veyrheim make:resource Product`.
- Added single-prompt companion file generation to `veyrheim make:resource` (Create mode). One yes/no prompt (default `Y`) stages a dialect-accurate SQL migration (`migrations/<ts>_create_<plural>.sql`), a field-aware SQL seeder (`seeds/<ts>_<snake>.sql`), and an HTTP integration test (`tests/<snake>_http.rs`) into the same `FileEditPlan`. Opt out individually via `--no-migration`, `--no-seeder`, and `--no-test`. Update mode and `make:entity` keep interactive follow-up prompts.
- Fixed `render_migration_file` and `generate_migration` to avoid duplicate migration version prefixes when multiple migrations are generated within the same second.
- Fixed workspace manifest inheritance (`default-features = false` on `[workspace.dependencies].veyrheim`) for MSRV Cargo 1.94 compatibility.
- Fixed `migrations:diff` on MySQL to map `UNIQUE` and `PRIMARY KEY` `String` columns without explicit `column_type` to `VARCHAR(255)` instead of `TEXT` (avoiding MySQL error 1170).

## [v0.7.0] - 2026-12-06

### Framework
- Omitted the Hydra Entrypoint (`GET /` and `HydraEntrypoint` schema) from generated OpenAPI 3.1 documents by default. Opt in with `OpenApiInfo::with_entrypoint()`. Calling `App::disable_entrypoint()` automatically hides the entrypoint in OpenAPI, while the runtime Hydra Entrypoint route remains unchanged.

## [cli-v0.6.0] - 2026-12-06

### CLI
- Updated `veyrheim new` and `veyrheim make:test` templates to target `veyrheim 0.6` with `features = ["test-utils"]` in `[dev-dependencies]` (`use veyrheim::test::TestClient;`) and point `--veyrheim-path` at the single `veyrheim` crate.
- Delegated `db` URL validation, parsing, and password redaction in `veyrheim-cli` to `veyrheim::orm::connect`.
- Fixed `syn` static inspection (`consume_unknown_meta` in `project_index.rs`) to parse generic handler types (such as `provider = OrmProvider<Product>`) and non-meta parenthesized attributes (such as `uri_variables(category_id: Uuid)`) without aborting `#[api(...)]` scanning.

## [v0.6.0] - 2026-12-06

### Framework
- Consolidated the workspace from 10 crates to 3 (`veyrheim-macros`, `veyrheim`, and private `veyrheim-cli`), reducing crates.io publishes from 9 to 2 while keeping every `veyrheim::{core, jsonld, schema, http, openapi, cache, orm, test, macros}` module path intact (ADR 0009).
- Extracted JSON Schema Draft 2020-12 generation into an always-on `veyrheim::schema` module with zero `utoipa` dependency (re-exported from `veyrheim::openapi`), removing `utoipa` from `test-utils` and enabling `/schemas/*.json` without `openapi`.
- Split HTTP caching into a pure-Rust `cache` feature (`ETag`, `304`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`, `InMemoryCachePurger`, zero `reqwest`) and an opt-in `varnish` feature (`VarnishBanPurger`, `DEFAULT_BAN_HEADER`, `CacheError::Transport`), cutting 199 transitive crates for apps that do not use Varnish `BAN`.
- Removed dead `DiscoveredResourceMeta`, empty OpenAPI marker features, and `GlobalProcessorHooks` (unified into `http::decorate::DecoratorRegistry`), split `http/app.rs` into `app.rs`, `docs.rs`, and `cli_hook.rs`, and unified `DATABASE_URL` parsing between `veyrheim::orm::connect` and `veyrheim-cli`.
- Replaced standalone `veyrheim-test` with `veyrheim = { ..., features = ["test-utils"] }` under `[dev-dependencies]` (`use veyrheim::test::TestClient;`).
- Removed the redundant `examples/bookstore` example in favor of the complete `examples/korsholm-api` e-commerce reference API (`make dev` now launches `korsholm-api`).

## [cli-v0.5.0] - 2026-12-06

### CLI
- Fixed `Table::render_styled` collapsing columns to single characters when a PTY reports zero width (`0x0`) by enabling `ContentArrangement::Dynamic` only when terminal width is positive.
- Fixed CLI integration and project-discovery tests failing in interactive terminals, under `CLICOLOR_FORCE=1`, or when `DATABASE_URL` is exported in the host shell.
- Removed dead legacy `create_*` maker entrypoints, superseded `*_interactive` resolvers, duplicate plain/styled rendering wrappers, and duplicated `syn` AST helpers across `veyrheim-cli`, added crate `README.md` and `LICENSE.md`, and updated `veyrheim new` project templates to target `veyrheim 0.5` and `veyrheim-test 0.5`.

## [v0.5.0] - 2026-12-06

### Framework
- Added dedicated `README.md`, `LICENSE.md`, `documentation`, `readme`, and `[package.metadata.docs.rs]` (`all-features = true`) metadata to all workspace crates and verified packaging inclusion in `scripts/release.sh check`.
- Fixed `veyrheim-test`'s `StaticFixtureProvider` to honor partial pagination consistently with `InMemoryStore`.
- Removed dead code and consolidated duplicated helpers across `veyrheim-core`, `veyrheim-macros`, `veyrheim-http`, `veyrheim-openapi`, `veyrheim-jsonld`, `veyrheim-cache`, `veyrheim-orm`, and `examples/bookstore` (which now delegates database URL validation and connection setup to `veyrheim::orm`), while expanding test coverage across all workspace crates.

## [cli-v0.4.0] - 2026-12-06

### CLI
- Reduced `veyrheim make:resource` scaffolding from 10 files to 3 (`mod.rs`, `entity/mod.rs`, `mapper/mod.rs`) backed by `OrmProvider<R>` and `OrmProcessor<R>`, added `--veyrheim-path` to `veyrheim new`, derived `ApiDto` in `veyrheim make:dto`, and updated `veyrheim new` project scaffolding to target `veyrheim 0.4` and `veyrheim-test 0.4`.
- Fixed `make:resource` relation codegen (`Iri::into_id()` and auto-imported relation targets) and fixed `db:query` SQLite untyped aggregate decoding (`COUNT(*)` returning integers instead of `NULL`).
- Changed `migrations:diff` SQLite `Decimal` column mapping from `TEXT` to `REAL` to match `sea-query` and `sqlx-sqlite` runtime decoding (breaking for existing SQLite schemas with `TEXT` decimal columns; SQLite stores `REAL` as IEEE 754 floating point).

## [v0.4.0] - 2026-12-06

### Framework
- Added `#[derive(ApiDto)]` with `DtoProbe` autoref detection so custom operation `input` and `output` DTOs emit typed OpenAPI 3.1 component schemas and run `garde` validation (`422 ConstraintViolation`) without breaking existing non-`ApiDto` structs.
- Added doc-comment fallback descriptions, property `example` attributes, custom `tag` overrides, and custom `GET`/`DELETE` `output` support without request body parsing in `veyrheim-core` and `veyrheim-macros`.
- Upgraded `veyrheim-openapi` and `veyrheim-http` with `servers`, `tags`, `contact`, `license`, `terms_of_service`, `external_docs`, automatic `SecurityRequirement` emission on protected operations, group-scoped schemas, unused empty Write/Patch/Collection schema pruning, `App::customize_openapi`, `App::scalar_html`, and interactive Swagger UI defaults (`persistAuthorization`, `filter`, `tryItOutEnabled`).
- Added `OrmResource`, `OrmMutableResource`, `OrmProvider<R>`, `OrmProcessor<R>`, `OrmItemProvider<R>`, `OrmCollectionProvider<R>`, `OrmCreateProcessor<R>`, `OrmUpdateProcessor<R>`, `OrmDeleteProcessor<R>`, `veyrheim::orm::connect()` (normalizing `mariadb://` to `mysql://` and redacting URL credentials on errors), and `DbErr` HTTP `409`/`422` mapping (typed `DbErr::sql_err()` for unique/foreign-key conflicts, text fallback for `NOT NULL`/`CHECK` and SQLite lock conflicts, redacted 500 responses) in `veyrheim-orm`. Note that `OrmResource::base_query` scopes collections only; single-item routes must use operation security, voters, or a custom `ItemProvider`.
- Added `examples/korsholm-api` as a 14-resource clothing e-commerce workspace example demonstrating `OrmProvider`/`OrmProcessor`, Argon2id + HS256 JWT auth, ownership isolation, transactional checkout/cancellation, and customized OpenAPI 3.1.

## [cli-v0.3.0] - 2026-12-06

### CLI
- Derived `make:entity` field types from the project database backend (`DATABASE_URL`, `Cargo.toml` `sea-orm` driver features, or `--db <sqlite|postgres|mysql>`) and rejected unsupported types per backend.
- Deduplicated field-wizard autocomplete to one lowercase alias per type and inferred smart defaults from `camelCase` and `snake_case` field names (`createdAt` to `datetime`, `isActive` to `boolean`, `price` to `decimal`, `description` to `text`, `metadata` to `jsonb` or `json`, and existing entity names to `relation`).
- Added Symfony MakerBundle-style column options (`length` on PostgreSQL and MySQL while skipping length on SQLite, `decimal` precision and scale, `nullable`, `unique`, and automatic `Eq` omission for floats) and full bidirectional relations (`ManyToOne`, `OneToMany`, `OneToOne`, and `ManyToMany` with consolidated inverse entity updates, `impl Related<...>` blocks, and composite-PK pivot entities wired into `src/lib.rs`).
- Extended `migrations:diff` and `db:schema:validate` to map `#[sea_orm(column_type = "...")]` attributes (`String(StringLen::N(N))`, `Text`, `Decimal(Some((p, s)))`, `JsonBinary`, `Json`), `NaiveTime`, `Vec<String>`, `i16`, and MySQL unsigned integers across SQLite, PostgreSQL, and MySQL.
- Updated `veyrheim new` project scaffolding to target `veyrheim 0.3` and `veyrheim-test 0.3`.

## [v0.3.0] - 2026-12-06

### Framework
- Bumped the 9 workspace framework crates to `0.3.0` alongside `cli-v0.3.0` and updated local multi-database test docs and `Makefile` workflow to invoke `docker compose` directly.

## [cli-v0.2.0] - 2026-12-05

### CLI
- Added Symfony-style console UX with Veyrheim brand theming, categorized command output on bare `veyrheim` and `--help`, colon-segment and namespace prefix resolution, project-aware dynamic shell completions, interactive `inquire` wizards, AST-based in-place resource and entity updaters, and staged diff previews.
- Enforced time-ordered UUID v7 primary keys (`id: Uuid`) across `make:resource` and `make:entity`, removing `--id-type`.
- Removed in-memory database scaffolding (`--db none`, `store.rs`, `--orm`) and rejected `:memory:` SQLite URLs so only file-backed SQLite, PostgreSQL, and MySQL are supported.
- Made starter resource creation optional in `veyrheim new` (no interactive resource prompt) and generated matching Docker `compose.yaml` files (`postgres:17` and `mysql:8.4`) alongside `.env`, `.env.example`, `dotenvy`, and non-in-memory tests targeting `veyrheim 0.2`.
- Fixed MySQL `Uuid` DDL generation to `BINARY(16)` and emitted `Decimal(Some((19, 4)))` on generated entity columns, verified against live SQLite, PostgreSQL 17, and MySQL 8.4 databases.

## [v0.2.0] - 2026-12-05

### Framework
- Made `LIKE` wildcard escaping in `veyrheim-orm` ANSI-portable (`ESCAPE '!'`) across SQLite, PostgreSQL, and MySQL.
- Added multi-database integration tests across file-backed SQLite, PostgreSQL 17, and MySQL 8.4 for `veyrheim-orm` and `examples/bookstore`, backed by `compose.yaml`, `make db-up`, `make test-db`, and the CI `test-databases` job.
- Updated `examples/bookstore` to require `.env` configuration via `dotenvy`, reject `:memory:` SQLite URLs, support SQLite, PostgreSQL, and MySQL drivers, and normalize `Decimal(19, 4)` prices across backends.

## [v0.1.0] - 2026-12-05

### Framework
- Compile-time `#[derive(ApiResource)]` macro with pure resource contracts, explicit `ItemProvider`, `CollectionProvider`, and `Processor` bindings, and compile-time filter and security validation.
- Content negotiation for JSON-LD, Hydra collections, Hydra error and constraint violation payloads, and OpenAPI 3.1 with Swagger UI, ReDoc, and Scalar mounts.
- Reusable `veyrheim-orm` query and pagination helpers, `veyrheim-cache` HTTP caching and IRI invalidation, and `veyrheim-test` HTTP test client and fakes.
- End-to-end `examples/bookstore` workspace example and Criterion HTTP overhead benchmarks.

## [cli-v0.1.0] - 2026-12-05

### CLI
- `veyrheim` CLI (`veyrheim-cli`) with 41 commands across 7 groups, `AppManifest` inspection, interactive makers, SQL-first migrations, `serve` hot-reload dev server, and shell completions.
- Prebuilt cross-platform binary release pipeline (`cli-vX.Y.Z` GitHub Releases, `SHA256SUMS.txt`, and `curl -fsSL https://veyrheim.vercel.app/install.sh | sh`).

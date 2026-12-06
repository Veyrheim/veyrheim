# ADR 0009: Workspace Crate Consolidation, Feature Isolation, and Cache Split

- **Status:** Accepted
- **Date:** 2026-12-06
- **Scope:** Consolidation from 10 workspace crates to 3 crates (`veyrheim-macros`, `veyrheim`, `veyrheim-cli`), zero-`utoipa` `veyrheim::schema` module, pure-Rust `cache` vs `reqwest`-backed `varnish` feature split, unified `DecoratorRegistry`, modularized `http` layer, and shared `DATABASE_URL` parsing.

---

## 1. Context

Through v0.5.0, the workspace split 19,339 lines of framework library code across 8 separate crates (`veyrheim`, `veyrheim-core`, `veyrheim-jsonld`, `veyrheim-http`, `veyrheim-openapi`, `veyrheim-cache`, `veyrheim-orm`, `veyrheim-test`) alongside `veyrheim-macros` and `veyrheim-cli`. Every downstream example and guide already imported runtime APIs through `veyrheim::*`, while the multi-crate split imposed real costs:

- Every framework release published 9 crates sequentially to crates.io with 25-second propagation delays, 429 rate-limit retry loops, 9 `README.md` files, and 9 `LICENSE.md` copies.
- Cargo features were forwarded across three `Cargo.toml` layers (`veyrheim`, `veyrheim-http`, and sub-crates), including three empty marker features in `veyrheim-openapi` (`swagger-ui`, `redoc`, `scalar`) and two separate `inventory` auto-discovery registries (one with zero callers).
- Internal tests and benchmarks required 34 `#[api(crate = ::veyrheim_core)]` overrides because they compiled inside sub-crates rather than against `veyrheim`.
- Enabling `cache` pulled `reqwest` and `rustls` (+199 transitive crates) even when an application only used pure-Rust `ETag`, `304 Not Modified`, `Cache-Control`, `Vary`, `Cache-Tags`, or `InMemoryCachePurger`.
- `veyrheim-test` depended on all of `veyrheim-openapi` (and `utoipa`) solely to call JSON Schema Draft 2020-12 builders that never referenced `utoipa`.
- `veyrheim-orm/src/connect.rs` and `veyrheim-cli/src/db/mod.rs` duplicated `DATABASE_URL` validation, scheme normalization, `:memory:` rejection, and SQLite path parsing.

## 2. Decisions

### 2.1 Three-crate workspace (`veyrheim-macros`, `veyrheim`, `veyrheim-cli`)

Consolidate all 8 library crates into `crates/veyrheim` while keeping the two crates required by Rust and release boundaries:

- **`veyrheim-macros`** (published #1, `proc-macro = true`): Required by Rust because `proc-macro` crates cannot export regular library items. Defaults to `::veyrheim::core` paths with zero workspace dependencies.
- **`veyrheim`** (published #2): Owns all framework modules behind Cargo features while preserving every public path (`veyrheim::{core, jsonld, schema, http, openapi, cache, orm, test, macros}`):
  - Always compiled (`--no-default-features`, zero HTTP, OpenAPI, ORM, `reqwest`, `tower`, or proc-macro dependencies): `core`, `jsonld`, and `schema`.
  - Default features: `macros`, `http`, `openapi`.
  - Opt-in features: `swagger-ui`, `redoc`, `scalar`, `orm`, `cache`, `varnish`, `auto-discovery`, `test-utils`, and `full`.
- **`veyrheim-cli`** (`publish = false`, released on `cli-v*` tags): Depends on `veyrheim` with `default-features = false` and `features = ["orm"]` for `AppManifest` types and shared database URL parsing.

`cargo test --workspace --no-default-features` and `cargo tree` checks enforce at compile time that `core`, `jsonld`, and `schema` remain decoupled from Axum, `utoipa`, `sea-orm`, and `reqwest`.

### 2.2 Standalone zero-`utoipa` `veyrheim::schema`

Move JSON Schema Draft 2020-12 generation out of `openapi` into `veyrheim::schema` (always compiled, pure `serde_json`). Re-export every symbol from `veyrheim::openapi` for compatibility. Both `/schemas/{ShortName}.json` routes and `veyrheim::test` schema assertions now work with `openapi` disabled and without `utoipa`.

### 2.3 Pure-Rust `cache` and opt-in `varnish` feature

Split HTTP caching into two features:

- `cache`: Pure-Rust RFC 9110 header helpers (`ETag`, `304`, `Cache-Control`, `Vary`, `Last-Modified`, `Cache-Tags`), `CachePurger`, `InMemoryCachePurger`, and `InvalidatingProcessorDecorator`. Pulls only `tracing` on top of core dependencies (72 crates total with `--no-default-features --features cache`, zero `reqwest` or TLS).
- `varnish`: Enables `cache` plus `reqwest` for `VarnishBanPurger`, `DEFAULT_BAN_HEADER`, and `CacheError::Transport` (271 crates with `--no-default-features --features varnish`).

### 2.4 Linked internal refactors

- Delete dead `DiscoveredResourceMeta` and collapse auto-discovery to one `inventory` registry (`http::DiscoveredResource`) and two `__register_discovered_resource!` macro arms.
- Delete `GlobalProcessorHooks` and `apply_global_processor_hooks`, moving global cache-purger processor wrapping into `http::decorate::DecoratorRegistry` as a single pass.
- Split `http/app.rs` into `http/app.rs` (builder and `BuiltApp`), `http/docs.rs` (Hydra, JSON Schema, OpenAPI, and UI route mounting), and `http/cli_hook.rs` (`AppManifest` and CLI hooks).
- Consolidate `DbBackendKind`, `ParsedDatabaseUrl`, `parse_database_url`, and `redact_database_url` in `veyrheim::orm::connect` and call them from `veyrheim-cli/src/db/mod.rs`.
- Replace standalone `veyrheim-test` with `veyrheim = { ..., features = ["test-utils"] }` under `[dev-dependencies]` (Cargo resolver 3 keeps `test-utils` and `tower` out of release binaries).
- Remove `examples/bookstore` so `examples/korsholm-api` is the single reference workspace example (`make dev` and CLI integration tests target `korsholm-api`).

## 3. Consequences

- Workspace crates drop from 10 to 3, and crates.io publishes per release drop from 9 to 2 (`veyrheim-macros`, then `veyrheim`).
- All 34 `#[api(crate = ::veyrheim_core)]` test and benchmark overrides are removed.
- Existing v0.5.0 crates remain immutable on crates.io for v0.5.x users. Applications upgrading from v0.5.x replace `veyrheim-test` in `[dev-dependencies]` with `veyrheim = { ..., features = ["test-utils"] }` (`use veyrheim::test::TestClient;`) and add the `varnish` feature only if they use `VarnishBanPurger`.

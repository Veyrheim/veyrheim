# ADR 0010: Ergonomic Attribute Macros, Interface-Tagged Autowiring, Module Discovery, and Declarative TOML `config/`

- **Status:** Accepted
- **Date:** 2026-12-07
- **Scope:** `#[api_resource]`, `#[api_dto]`, `#[authenticator]`, `#[voter]`, `#[hook]`, `discover_modules!`, default-on `inventory` autowiring (`App::discover`, `App::auto`), declarative TOML `config/` (`App::from_config`, `VeyrheimConfig`), built-in `/health` and root redirect, `BuiltApp::serve`, and updated `korsholm-api` and `veyrheim-cli` templates.

---

## 1. Context

Building a complete multi-resource application (`examples/korsholm-api`) surfaced four areas of avoidable boilerplate:

1. **Derive repetition on resources and DTOs.** Because Rust derive macros cannot attach companion derives or helper attributes, every resource struct repeated `#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]`, `#[garde(allow_unvalidated)]`, `short_name = "..."`, `provider = OrmProvider<T>`, `processor = OrmProcessor<T>`, `validate`, and `#[api(read, identifier)]` on `id`. Every custom DTO repeated `#[derive(Debug, Clone, Serialize/Deserialize, garde::Validate, ApiDto)]` and `#[garde(allow_unvalidated)]`.
2. **Programmatic OpenAPI and bootstrap boilerplate.** `examples/korsholm-api/src/openapi.rs` required 237 lines of Rust builder calls for OpenAPI metadata, servers, tags, `x-logo`, `x-tagGroups`, Scalar HTML, and a JSON `/health` endpoint.
3. **Manual registration in `src/lib.rs`.** Adding a new resource, voter, hook, or authenticator required editing `src/lib.rs` to add `pub mod`, `use crate::...`, and `.resource::<T>()` / `.voter(...)` / `.hook(...)` / `.authenticator(...)`.
4. **Manual server bootstrap in `src/main.rs`.** Every project repeated `TcpListener::bind`, `handle_cli_hook()`, root redirect wiring, and `axum::serve`.

All improvements must preserve Veyrheim's four fixed pillars: JSON-LD and Hydra wire format, pure API resource contracts free of persistence attributes, explicit per-operation providers and processors, and compile-time validation in `rustc`.

---

## 2. Decisions

### 2.1 Attribute macros `#[api_resource(...)]` and `#[api_dto(...)]`

- `veyrheim-macros` adds `#[api_resource(...)]` for structs and unit-variant enums, rewriting the item before `#[derive(ApiResource)]` runs:
  - Injects missing `Debug`, `Clone`, `Default` on structs (and `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq` on enums) without duplicating user-supplied derives.
  - Detects `#[garde(...)]` on struct or fields (or explicit `validate`) and automatically attaches `::veyrheim::garde::Validate` and `#[garde(allow_unvalidated)]`.
  - Expands `orm` to `provider = ::veyrheim::orm::OrmProvider<T>, processor = ::veyrheim::orm::OrmProcessor<T>` and `orm = "read"` to `provider = ::veyrheim::orm::OrmProvider<T>`.
  - Auto-marks a field literally named `id` as `#[api(read, identifier)]` when no field declares an explicit `identifier`, and infers a default kebab-case plural `path` when omitted.
- `veyrheim-macros` adds `#[api_dto]` / `#[api_dto(input)]` / `#[api_dto(output)]`, injecting `Debug`, `Clone`, Serde derives (using `::veyrheim::core::__private::serde`), `ApiDto`, and automatic `garde::Validate` + `#[garde(allow_unvalidated)]` when `#[garde(...)]` attributes are present.
- `#[derive(ApiResource)]` and `#[derive(ApiDto)]` remain fully supported for backwards compatibility and low-level control.

### 2.2 Interface-tagged service autowiring and module discovery

- `auto-discovery` is enabled in `veyrheim`'s default feature set (while `--no-default-features` remains zero-`inventory`, zero-HTTP).
- `veyrheim-macros` adds `#[authenticator(...)]`, `#[voter(...)]`, and `#[hook(...)]` (with optional `priority = <i32>`), mirroring `#[provider(...)]` and `#[processor(...)]`. Each generates the struct, `const fn new(...)`, startup `from_registry(&StateRegistry)` state injection, and `inventory` registration (`DiscoveredAuthenticator`, `DiscoveredVoter`, `DiscoveredHook`).
- `App::discover()` (enabled automatically by `App::from_config` and `App::auto`) resolves discovered resources, authenticators, voters, and hooks inside `App::build()` after all `.state(...)` calls, failing fast with `BuildError::MissingServiceState` or `BuildError::MultipleAuthenticators` when invalid. Explicit registrations take precedence and deduplicate cleanly.
- `veyrheim::discover_modules!()` scans `src/` at compile time and emits sorted `pub mod <name>;` declarations (paired with a 3-line `build.rs` emitting `cargo:rerun-if-changed=src` so Cargo tracks newly dropped files with zero extra `[build-dependencies]`). Projects may still declare explicit `pub mod` items whenever preferred.

### 2.3 Declarative TOML `config/` and built-in endpoints

- `veyrheim` adds the default-on `config` feature (`veyrheim::config::VeyrheimConfig`), reusing the workspace `toml` crate with zero extra parser dependencies.
- `App::from_config("config")` and `App::auto()` load `config/veyrheim.toml`, merge optional split section files (such as `config/openapi.toml` and `config/cache.toml`), apply optional `config/veyrheim.<APP_ENV>.toml` and `config/veyrheim.local.toml` overrides, expand `${VAR}` and `${VAR:-default}` placeholders, and load `openapi.description_file` when configured. Relative paths fall back to `$CARGO_MANIFEST_DIR` for seamless Cargo workspace execution.
- `OpenApiInfo` adds first-class `with_logo(...)` (`info.x-logo`), `with_tag_group(...)` (`x-tagGroups`), and `register_health_endpoint(...)`.
- `App` adds `.health(HealthRouteConfig)`, `.root_redirect(target)`, and `.bind_addr(addr)` (all driven from `config/`), and `BuiltApp` adds `.bind_addr()`, `.serve()`, and `.serve_on(addr)` which run CLI hooks before serving Axum traffic.

### 2.4 `korsholm-api` and `veyrheim-cli` alignment

- `examples/korsholm-api` deletes `src/openapi.rs` (237 lines), moves OpenAPI and runtime configuration to `config/{veyrheim.toml,openapi.toml,api_description.md}`, shrinks `src/lib.rs` to `discover_modules!()` + `App::auto()?.state(db).state(jwt.clone()).build()`, shrinks `src/main.rs` to `app.serve().await?`, and migrates all 14 resources, 10 custom DTOs, and 3 services to the new attribute macros.
- `veyrheim-cli` static AST scanners (`project_index.rs`, `inspect.rs`, `makers/updater.rs`) recognize both `#[api_resource]` and `#[derive(ApiResource)]`. `wiring.rs` skips redundant `src/lib.rs` edits when `discover_modules!()` or `App::auto()` is present. `veyrheim new` and `make:*` templates scaffold `build.rs`, `config/`, and the new attribute macros out of the box.

---

## 3. Consequences

- Standard resource contracts, custom DTOs, services, and `src/lib.rs` / `src/main.rs` entrypoints require a fraction of the previous code with zero loss of compile-time safety or runtime behavior.
- Existing applications using `#[derive(ApiResource)]`, `#[derive(ApiDto)]`, explicit `pub mod`, and manual `App::new()` builders continue to compile and behave identically.

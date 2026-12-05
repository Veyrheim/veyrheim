# ADR 0007: CLI console, `AppManifest` introspection, SQL migrations, and interactive makers

- **Status:** Accepted
- **Date:** 2026-12-05

## Context

Veyrheim computes resource metadata at compile time and validates provider bindings during `App::build()`. Teams also need a command-line console for daily development and deployment work. That console must inspect mounted routes, resources, security rules, and container state. It must also run a local server with hot reload, manage SQL schemas across SQLite, PostgreSQL, and MySQL, and generate project code.

Four constraints guide the design of `veyrheim-cli` and its framework hooks:

1. Normal HTTP server startup must not allocate introspection data or run CLI logic when no hook flag is active.
2. Application introspection must reflect real compiled bindings when possible, and still work against a running server or a crate that fails to compile.
3. Database migrations must remain plain SQL files so teams can review and run them with standard database tools, while `#[derive(ApiResource)]` structs stay free of persistence attributes.
4. Interactive file generation and `.env` loading must stay deterministic, idempotent, and free of `unsafe` process environment mutation.

## Decisions

### 1. Shared `AppManifest` contract, lazy CLI hooks, and three-tier inspection

`veyrheim-core` owns the serialized introspection contract in `crates/veyrheim-core/src/manifest.rs` (`veyrheim_core::manifest`). Compiled applications and CLI commands share one schema while keeping `veyrheim-core` independent of HTTP and CLI crates.

- `AppManifest` carries `MANIFEST_SCHEMA_VERSION` (`1`), `ManifestSource` (`AppHook`, `LiveOpenApi`, or `StaticSource`), framework endpoints (`EndpointsManifest`), security setup (`SecurityManifest`), container registrations (`ContainerManifest`), resources (`ResourceManifest`), mounted routes (`RouteManifest` and `RouteKind`), and optional Hydra and OpenAPI JSON documents.
- `BuiltApp::manifest()` in `crates/veyrheim-http/src/app.rs` builds `AppManifest` lazily on demand from lightweight static type names and paths held on `BuiltApp`. Normal HTTP server startup performs zero manifest allocation.
- `BuiltApp::handle_inspect_cli()` checks for `--veyrheim-inspect` (`MANIFEST_ARG`) or `VEYRHEIM_INSPECT=1` (`MANIFEST_ENV_VAR`). When active, it writes `AppManifest` JSON to stdout and returns `Ok(true)` before the server binds a socket. When `VEYRHEIM_INSPECT_FRAMED=1` (`MANIFEST_FRAMED_ENV_VAR`) is also set, output wraps the JSON between `MANIFEST_BEGIN_MARKER` (`___VEYRHEIM_MANIFEST_BEGIN___`) and `MANIFEST_END_MARKER` (`___VEYRHEIM_MANIFEST_END___`). `AppManifest::extract_from_output()` reads only the framed slice so stray startup logs on stdout do not break parsing.
- `BuiltApp::handle_cli_hook()` runs `BuiltApp::handle_inspect_cli()` first. It then checks for `--veyrheim-purge-iris` (`PURGE_IRIS_ARG`) or `VEYRHEIM_PURGE_IRIS` (`PURGE_IRIS_ENV_VAR`). When an IRI purge is requested and the `cache` feature is enabled, it calls the registered `CachePurger`, prints a JSON summary, and returns `Ok(true)`. Generated projects and `examples/bookstore/src/main.rs` invoke `app.handle_cli_hook().await?` before listening.
- `inspect_project()` in `crates/veyrheim-cli/src/inspect.rs` resolves an `AppManifest` through a three-tier fallback chain configured by `InspectOptions`:
  1. When `--url` is passed, `inspect_project()` fetches OpenAPI 3.1 JSON and optional Hydra `ApiDocumentation` over HTTP. It constructs a `ManifestSource::LiveOpenApi` manifest with `manifest_from_openapi()`.
  2. Otherwise, unless `--static-only` is set, `inspect_project()` runs the project binary with `--veyrheim-inspect`, `VEYRHEIM_INSPECT=1`, `VEYRHEIM_INSPECT_FRAMED=1`, and `RUST_LOG=off`. Passing `--no-build` runs an already-built binary in `target/` instead of `cargo run --quiet`. Parsing stdout with `AppManifest::extract_from_output()` produces a `ManifestSource::AppHook` manifest.
  3. When `--static-only` is set or the compiled hook fails, `inspect_static()` scans `.rs` files under `src/` with `syn`. It builds a `ManifestSource::StaticSource` manifest from `#[derive(ApiResource)]` structs and appends a fallback warning to `InspectResult::warnings`.

### 2. Colon-namespaced command taxonomy, abbreviations, styling, and dynamic completions

`COMMAND_SPECS` and `CommandGroup` in `crates/veyrheim-cli/src/resolver.rs` form the single registry for all 41 commands across 7 groups, shared by `Cli` and `Command` in `crates/veyrheim-cli/src/cli.rs`, `run_list_styled()` in `crates/veyrheim-cli/src/inspect_cmds.rs`, and the categorized `veyrheim --help` output:

- General (4): `list`, `about`, `doctor`, `completions`.
- Lifecycle (4): `new`, `serve`, `build`, `start`.
- Inspection and Debug (8): `route:list`, `route:match`, `debug:resource`, `debug:security`, `debug:state`, `openapi:export`, `hydra:export`, `cache:purge`.
- Make (13): `make:resource`, `make:entity`, `make:mapper`, `make:provider`, `make:processor`, `make:dto`, `make:voter`, `make:authenticator`, `make:hook`, `make:filter`, `make:test`, `make:seeder`, `make:migration`.
- Database (5): `db:create`, `db:drop`, `db:query`, `db:seed`, `db:schema:validate`.
- Migrations (6): `migrations:generate`, `migrations:diff`, `migrations:migrate`, `migrations:rollback`, `migrations:status`, `migrations:fresh`.
- Codegen (1): `generate:ts`.

Command parsing, resolution, and rendering follow five shared rules:

- Every colon-namespaced command defines a kebab-case alias (such as `route-list`, `make-resource`, `db-schema-validate`, `migrations-migrate`, and `generate-ts`). Additional aliases support common short names and alternate namespaces (`dev`, `check`, `completion`, `debug:router`, `router:match`, `debug:container`, `api:openapi:export`, `api:hydra:export`, `cache:clear`, `schema:validate`, `migration:generate`, `migration:diff`, `migration:up`, `migration:down`, `migration:status`, and `migration:fresh`).
- Before `Cli::parse_from_styled()`, `resolver::rewrite_argv()` resolves unambiguous Symfony-style colon-segment and prefix abbreviations (`r:l` to `route:list`, `ma:r` to `make:resource`, `db:s:v` to `db:schema:validate`), disambiguates ambiguous prefixes, and suggests close typos via Levenshtein and subsequence scoring. Running bare `veyrheim`, `veyrheim list`, or `veyrheim --help` prints the categorized command list from `COMMAND_SPECS`.
- Global flags cover interactivity (`-n`/`--no-interaction`), ANSI styling (`--color auto|always|never` and `--no-color`, honoring `NO_COLOR`, `CLICOLOR`, and `CLICOLOR_FORCE`), and write confirmation (`-y`/`--yes` to auto-accept file edit previews without disabling interactive prompts).
- `theme.rs` and `console.rs` apply the Veyrheim brand palette (`brand/tokens.json`), `comfy-table` styled tables, unified diffs, error chains, SQL highlighting, and stderr spinners (`indicatif`). Structured `--format json` output and `--no-color` runs emit zero ANSI escape sequences.
- `main.rs` invokes `clap_complete::CompleteEnv::with_factory(Cli::command).complete()` as its first statement. `veyrheim completions <shell>` emits dynamic `COMPLETE=<shell>` registration by default, `--static` emits an offline script, and `--install` idempotently appends the registration snippet to the shell RC file. Dynamic value completers in `crates/veyrheim-cli/src/completions.rs` read `ProjectIndex` to complete live resource names, entity names, and route paths without compiling.

### 3. Built-in hot reload in `veyrheim serve` and safe `.env` parsing

`run_serve()` in `crates/veyrheim-cli/src/lifecycle.rs` embeds filesystem watching through `notify::recommended_watcher` with no external watcher binary required.

- `run_serve()` watches `src/`, `Cargo.toml`, `.env`, `.env.local`, and any `--watch-path` entries. `should_trigger_reload()` accepts `.rs`, `Cargo.toml`, `Cargo.lock`, `.env`, `.env.local`, `.sql`, and `.html` changes. It ignores `target/`, `.git/`, SQLite database files, editor swap and backup files, and `.DS_Store`.
- File events are debounced using `--debounce-ms` (default 300 ms, minimum 50 ms). On each accepted change, `run_serve()` runs `cargo build` and then spawns the compiled binary directly via `resolve_binary_path()`.
- Spawning the compiled binary directly avoids running `cargo run` as a long-lived child process. On restarts and `Ctrl-C`, `veyrheim serve` terminates and awaits the binary process directly so the listening port closes with no orphan process left behind. When a rebuild fails, the previous server process keeps running until a valid build succeeds. `run_build()` and `run_start()` share `resolve_binary_path()` so production launches also spawn the binary directly.
- `ProjectContext::discover()` in `crates/veyrheim-cli/src/project.rs` parses `.env` and `.env.local` files with `dotenvy::from_path_iter()` into `ProjectContext::env_vars` (`BTreeMap<String, String>`). Because `ProjectContext` stores parsed values in a map, the CLI never mutates its own process environment with `unsafe` code. Process environment variables override `.env.local`, `.env.local` overrides `.env`, and package files override workspace files. `ProjectContext::apply_env_to_command()` and `ProjectContext::apply_env_to_tokio_command()` pass parsed variables to spawned child processes.

### 4. SQL-first migrations, `SeaORM` entity diffing, and live schema validation

Database operations, migrations, and schema checks live in `crates/veyrheim-cli/src/db/` and support only file-backed SQLite, PostgreSQL, and MySQL through `DbBackendKind`. There is no in-memory database target, and `db:*` and `migrations:*` commands reject `:memory:` SQLite URLs.

- Migrations live as plain SQL scripts in `migrations/`. `generate_migration()` in `crates/veyrheim-cli/src/db/migrations.rs` writes timestamped `<YYYYMMDDHHMMSS>_<snake_name>.sql` files with `-- migrate:up` and `-- migrate:down` markers. `load_migrations()` also reads paired `<version>_<name>.up.sql` and `<version>_<name>.down.sql` files and rejects duplicate version prefixes.
- Applied versions are stored in `_veyrheim_migrations` (`version`, `name`, `checksum`, `applied_at`). `compute_checksum()` computes a deterministic 64-bit FNV-1a hexadecimal digest of `up_sql`. `migration_status()` classifies each version as `MigrationState::Applied`, `MigrationState::Pending`, `MigrationState::ChecksumMismatch`, or `MigrationState::MissingFile`. Outside `--dry-run`, `migrate_up()` refuses to run if an applied migration has a checksum mismatch.
- `migrate_up()` and `migrate_down()` split multi-statement scripts with `split_sql_statements()` and run each migration inside its own database transaction. The splitter handles single-quoted strings, double-quoted identifiers, SQL comments, and PostgreSQL dollar-quoted blocks. Destructive commands (`db:drop` via `drop_database()` and `migrations:fresh` via `migrate_fresh()`) require `--force`.
- `scan_sea_orm_entities()` in `crates/veyrheim-cli/src/db/schema_diff.rs` parses `#[derive(DeriveEntityModel)]` structs under `src/` with `syn` into `EntityTableSpec` and `EntityColumnSpec` definitions mapped to backend-specific SQL types. For `Uuid` columns, SQLite maps to `TEXT`, PostgreSQL maps to `UUID`, and MySQL maps to `BINARY(16)` to match `sqlx-mysql`.
- `introspect_database_schema()` queries live table and column metadata across SQLite (`sqlite_master` and `PRAGMA table_info`), PostgreSQL (`information_schema.columns` in `public`), and MySQL (`information_schema.columns` for `DATABASE()`). It skips internal `sqlite_*` tables and `_veyrheim_migrations`.
- `compute_schema_diff()` builds a `SchemaDiff` from scanned entities and live tables. `migrations:diff` (`generate_diff_migration()` and `render_diff_sql()`) writes additive `CREATE TABLE` and `ALTER TABLE ... ADD COLUMN` statements with matching `-- migrate:down` rollbacks and never generates destructive drops automatically. `db:schema:validate` (`validate_schema()`) checks `SchemaDiff::is_empty()` and exits non-zero when missing or extra tables or columns exist.

### 5. Interactive makers, `ProjectIndex`, AST updaters, diff previews, and idempotent `src/lib.rs` wiring

Code generators in `crates/veyrheim-cli/src/makers/`, `crates/veyrheim-cli/src/scaffold_project.rs`, and `crates/veyrheim-cli/src/scaffold_resource.rs` share a project-aware prompt abstraction, staged file edit previews, and deterministic `src/lib.rs` wiring.

- `veyrheim new` targets only file-backed SQLite (default), PostgreSQL, or MySQL with `.env` and `.env.example` configuration, `dotenvy`, `sea-orm`, and `tests/api_test.rs`. It does not prompt for or create a starter resource by default (`--resource <Name>` is optional). When `--resource` is omitted, it creates an empty API with `migrations/.gitkeep` and `seeds/.gitkeep` ready for `make:resource`. When `--db` is `postgres` or `mysql`, `veyrheim new` also generates a matching Docker `compose.yaml` (`postgres:17` or `mysql:8.4`) alongside `.env` and `.env.example`. `make:resource` and `make:test` generate SeaORM slices directly with `.env` configuration and no `--orm` flag.
- `ProjectIndex` in `crates/veyrheim-cli/src/project_index.rs` scans `src/` with `syn` in milliseconds without invoking `cargo build`. It discovers `#[derive(ApiResource)]` structs, `#[derive(DeriveEntityModel)]` entities, route templates, shared state types, `is_granted(...)` security attributes, and migration filenames.
- `Prompter` in `crates/veyrheim-cli/src/prompt.rs` defines `text()`, `text_with_options()`, `confirm()`, `select()`, `select_items()`, and `multi_select()`. On TTYs, `TerminalPrompter` delegates to `InquirePrompter` with Veyrheim brand styling, fuzzy tab-completion (`FuzzyCompleter`), inline validation retries, and clean `Esc`/`Ctrl-C` cancellation (`PromptCancelled`, exit code 130). `IoPrompter<R, W>` and `NonInteractivePrompter` keep scripted unit tests and `-n` CI runs deterministic with no pseudo-terminal required.
- All 13 `make:*` commands and `migrations:generate` accept omitted positional arguments and prompt only for missing values using `ProjectIndex` suggestions. `field_wizard.rs` guides field-by-field entry with type aliases (`?` prints the type table), nullability, filterable, sortable, and relation prompts.
- When `make:resource` or `make:entity` targets a slice that already exists and `--force` is not set, `resolve_resource_wizard()` and `resolve_entity_wizard()` switch to update mode. `makers/updater.rs` parses existing files with `syn` and plans in-place field additions across the resource contract, `SeaORM` entity, bidirectional mapper, and create/update processors.
- `FileEditPlan` in `crates/veyrheim-cli/src/makers/plan.rs` stages every `Create` and `Modify` operation, including pre-computed `src/lib.rs` wiring from `apply_wiring_to_source()`. Interactive runs render a summary table and unified diffs before prompting to apply unless `-y`/`--yes` is set, and refuse to overwrite existing `Create` targets unless `--force` is passed. After `make:resource` or `make:entity` succeeds interactively, `prompt_follow_up()` offers optional chaining into `migrations:diff`, `make:migration`, `make:test`, or `make:seeder`.
- `apply_wiring_to_source()` and `wire_into_lib_rs()` in `crates/veyrheim-cli/src/wiring.rs` wire `WireItem` variants (`Module`, `Resource`, `Voter`, `Hook`, and `Authenticator`) into `src/lib.rs` unless `--no-wire` is set. Wiring inserts missing `pub mod`, `use`, and `App::new()` builder lines before `.build()`, stays idempotent across reruns, and emits exact manual hints when no `App::new()` chain is present.

### 6. Binary-only CLI distribution and independent release cadence

`veyrheim-cli` stays in the `veyrheim/` Cargo workspace with `publish = false` and an independent `version` in `crates/veyrheim-cli/Cargo.toml`. It ships prebuilt binaries on GitHub Releases rather than publishing a crate to crates.io.

- Because `veyrheim-cli` stays in the workspace, `make ci` verifies `AppManifest` contracts, `veyrheim-openapi` codegen, and `examples/bookstore` together on every commit.
- Prebuilt binaries install without compiling `veyrheim-cli` dependencies (`sea-orm` with `sqlx-all`, `notify`, `reqwest`, `syn`, and `clap`) on user machines. `publish = false` keeps crates.io limited to the 9 library crates.
- `scripts/release.sh` separates the two release streams, and `Makefile` exposes it as `make release-check` and `make release TARGET=crates|cli VERSION=X.Y.Z`. `scripts/release.sh check` verifies that the 9 publishable crates share `[workspace.package].version` in dependency order and that private workspace crates (`veyrheim-cli` and `bookstore`) keep `publish = false`.
- `scripts/release.sh crates <VERSION>` bumps `Cargo.toml` and creates the annotated `v<VERSION>` tag. Pushing that tag runs `.github/workflows/release-crates.yml` to verify the workspace, publish the 9 library crates to crates.io in dependency order, and create a GitHub Release.
- `scripts/release.sh cli <VERSION>` bumps only `crates/veyrheim-cli/Cargo.toml` and creates the annotated `cli-v<VERSION>` tag. Pushing that tag runs `.github/workflows/release-cli.yml` to build release archives for Linux (`x86_64`, `aarch64`), macOS (`aarch64`, `x86_64`), and Windows (`x86_64`). The workflow then generates `SHA256SUMS.txt`, attaches `scripts/install.sh`, and publishes a GitHub Release.
- `scripts/install.sh` resolves the latest `cli-v*` release or the tag passed via `VEYRHEIM_VERSION` or a positional argument. It downloads the matching macOS or Linux archive, checks its SHA-256 digest against `SHA256SUMS.txt`, and installs `veyrheim` into `VEYRHEIM_INSTALL_DIR`, which defaults to `$HOME/.local/bin`.
- `docs/public/install.sh` and `docs/vercel.json` serve the installer at `https://veyrheim.vercel.app/install.sh`, and at `https://veyrheim.dev/install.sh` once the custom domain is active. When the sibling `docs/` checkout is present, `scripts/release.sh check` verifies that `scripts/install.sh` matches `../docs/public/install.sh`.

## Consequences

- `veyrheim-core` stays independent of `axum`, `clap`, `notify`, `syn`, and `sea-orm` while defining the single `AppManifest` contract shared by `veyrheim-http` and `veyrheim-cli`.
- Inspection commands return exact compiled routes, handlers, security expressions, and OpenAPI or Hydra documents, and fall back to static source scanning when a crate does not compile.
- `veyrheim serve` runs with no external watcher binary, releases listening ports on restarts and `Ctrl-C`, and loads `.env` files without `unsafe` code.
- SQL migrations stay portable across SQLite, PostgreSQL, and MySQL, while `migrations:diff` and `db:schema:validate` detect schema drift without adding persistence attributes to `#[derive(ApiResource)]` structs.
- Interactive makers, AST-based resource and entity updaters, diff previews, command abbreviation resolution, and `src/lib.rs` auto-wiring remain deterministic and unit-testable in CI without pseudo-terminals, while TTY sessions get rich `inquire` prompts, Veyrheim brand styling, and project-aware dynamic completions.
- `veyrheim-cli` ships updates on `cli-vX.Y.Z` tags without bumping the 9 crates.io packages, and users install prebuilt binaries with `scripts/install.sh`.

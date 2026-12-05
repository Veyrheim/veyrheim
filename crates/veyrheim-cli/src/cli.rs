//! Command-line argument parsing and dispatch for the `veyrheim` binary.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::completions::{CompletionShell, generate_completions};
use crate::db::migrations::{
    MigrationRunReport, generate_migration, migrate_down, migrate_fresh, migrate_up,
    migration_status, render_migration_status,
};
use crate::db::schema_diff::{generate_diff_migration, validate_schema};
use crate::db::{
    create_database, drop_database, redact_database_url, run_query, run_seeds, test_connection,
};
use crate::inspect::{InspectOptions, InspectResult, inspect_project};
use crate::inspect_cmds::{
    CachePurgeOptions, RouteListFilter, build_doctor_checks, export_hydra, export_openapi,
    match_route, render_about, render_debug_resource, render_debug_security, render_debug_state,
    render_doctor_report, render_route_list, render_route_match, run_cache_purge, run_list,
};
use crate::lifecycle::{BuildOptions, ServeOptions, StartOptions, run_build, run_serve, run_start};
use crate::makers::authenticator::{create_authenticator, resolve_authenticator_interactive};
use crate::makers::dto::{DtoKind, MakeDtoOptions, create_dto};
use crate::makers::entity::{create_entity, resolve_entity_interactive};
use crate::makers::filter::{MakeFilterOptions, create_filter};
use crate::makers::hook::{MakeHookOptions, create_hook};
use crate::makers::mapper::{MakeMapperOptions, create_mapper};
use crate::makers::maybe_wire;
use crate::makers::processor::{create_processor, resolve_processor_interactive};
use crate::makers::provider::{create_provider, resolve_provider_interactive};
use crate::makers::seeder::{MakeSeederOptions, SeederFormat, create_seeder};
use crate::makers::test_gen::{MakeTestOptions, create_test};
use crate::makers::voter::{MakeVoterOptions, create_voter};
use crate::naming::{to_kebab_case, to_pascal_case, to_snake_case};
use crate::output::OutputFormat;
use crate::project::ProjectContext;
use crate::prompt::{Prompter, TerminalPrompter};
use crate::scaffold_project::{create_project_for_spec, resolve_new_project_interactive};
use crate::scaffold_resource::{
    FieldSpec, create_resource_with_security, resolve_resource_options_interactive,
};
use crate::ts_codegen::{TsCodegenOptions, generate_typescript_from_openapi};
use crate::wiring::WireItem;

/// Command-line scaffolding, inspection, database, and code-generation tool for **Veyrheim**.
#[derive(Debug, Parser)]
#[command(name = "veyrheim", version, about, long_about = None)]
pub struct Cli {
    /// Disable interactive prompts and use defaults or fail when required values are missing.
    #[arg(short = 'n', long, global = true)]
    pub no_interaction: bool,

    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Shared flags for commands that introspect a Veyrheim application.
#[derive(Debug, Clone, Default, Args)]
pub struct InspectArgs {
    /// Introspect a running server URL instead of invoking the local binary hook.
    #[arg(long)]
    pub url: Option<String>,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Cargo binary target name override.
    #[arg(long)]
    pub bin: Option<String>,
    /// Use static source-file analysis without compiling or executing the binary.
    #[arg(long)]
    pub static_only: bool,
    /// Skip `cargo build` and invoke an already-compiled binary directly.
    #[arg(long)]
    pub no_build: bool,
    /// Project directory override (defaults to current working directory).
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

impl InspectArgs {
    fn to_options(&self) -> InspectOptions {
        InspectOptions {
            url: self.url.clone(),
            package: self.package.clone(),
            bin: self.bin.clone(),
            static_only: self.static_only,
            no_build: self.no_build,
        }
    }
}

/// Shared flags for database and migration commands.
#[derive(Debug, Clone, Default, Args)]
pub struct DbArgs {
    /// Explicit database connection URL (overrides `DATABASE_URL` and `.env`).
    #[arg(long)]
    pub database_url: Option<String>,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Project directory override (defaults to current working directory).
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

/// Top-level `veyrheim` CLI subcommands, grouped by domain.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// General commands (`list`, `about`, `doctor`, `completions`).
    #[command(flatten)]
    General(Box<GeneralCommand>),

    /// Project lifecycle commands (`new`, `serve`, `build`, `start`).
    #[command(flatten)]
    Lifecycle(Box<LifecycleCommand>),

    /// Inspection, debugging, export, and cache commands.
    #[command(flatten)]
    Inspect(Box<InspectCommand>),

    /// Scaffolding and code-generation `make:*` commands.
    #[command(flatten)]
    Make(Box<MakeCommand>),

    /// Database management commands (`db:*`).
    #[command(flatten)]
    Database(Box<DatabaseCommand>),

    /// SQL migration commands (`migrations:*`).
    #[command(flatten)]
    Migrations(Box<MigrationsCommand>),

    /// Client code generation commands (`generate:*`).
    #[command(flatten)]
    Codegen(Box<CodegenCommand>),
}

/// General CLI commands (`list`, `about`, `doctor`, `completions`).
#[derive(Debug, Subcommand)]
pub enum GeneralCommand {
    /// List all available commands grouped by namespace.
    List,

    /// Display application, project, and toolchain summary.
    About {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Run diagnostic checks on Rust toolchain, project, app introspection, and database.
    #[command(visible_alias = "check")]
    Doctor {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Explicit database connection URL to verify.
        #[arg(long)]
        database_url: Option<String>,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Generate shell completion scripts (`bash`, `zsh`, `fish`, `elvish`, `powershell`).
    #[command(visible_alias = "completion")]
    Completions {
        /// Target shell (`bash`, `zsh`, `fish`, `elvish`, or `powershell`).
        shell: String,
    },
}

/// Arguments for `veyrheim serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Interface address to bind.
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,
    /// TCP port to bind.
    #[arg(long, default_value_t = 3000)]
    pub port: u16,
    /// Disable filesystem watching and hot reload.
    #[arg(long)]
    pub no_watch: bool,
    /// Open interactive documentation in the default browser once ready.
    #[arg(long)]
    pub open: bool,
    /// Path appended to `http://{host}:{port}` when `--open` is enabled.
    #[arg(long, default_value = "/docs")]
    pub open_path: String,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Cargo binary target name override.
    #[arg(long)]
    pub bin: Option<String>,
    /// Build and run using the `--release` profile.
    #[arg(long)]
    pub release: bool,
    /// Additional filesystem paths to watch for hot-reload triggers.
    #[arg(long = "watch-path")]
    pub watch_paths: Vec<PathBuf>,
    /// Debounce window in milliseconds before triggering a rebuild.
    #[arg(long, default_value_t = 300)]
    pub debounce_ms: u64,
    /// Project directory override.
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

/// Arguments for `veyrheim build`.
#[derive(Debug, Args)]
pub struct BuildArgs {
    /// Build the `debug` profile instead of `--release`.
    #[arg(long)]
    pub debug: bool,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Cargo binary target name override.
    #[arg(long)]
    pub bin: Option<String>,
    /// Rust target triple (`--target`).
    #[arg(long)]
    pub target: Option<String>,
    /// Comma-separated Cargo feature list (`--features`).
    #[arg(long)]
    pub features: Option<String>,
    /// Enable all Cargo features (`--all-features`).
    #[arg(long)]
    pub all_features: bool,
    /// Write the OpenAPI 3.1 JSON document to this path after building.
    #[arg(long)]
    pub dump_openapi: Option<PathBuf>,
    /// Project directory override.
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

/// Arguments for `veyrheim start`.
#[derive(Debug, Args)]
pub struct StartArgs {
    /// Interface address override for `BIND_ADDR`.
    #[arg(long)]
    pub host: Option<String>,
    /// TCP port override for `BIND_ADDR`.
    #[arg(long)]
    pub port: Option<u16>,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Cargo binary target name override.
    #[arg(long)]
    pub bin: Option<String>,
    /// Run the `debug` profile binary instead of `release`.
    #[arg(long)]
    pub debug: bool,
    /// Automatically build the binary if it does not exist yet.
    #[arg(long)]
    pub build: bool,
    /// Apply pending database migrations before starting the server.
    #[arg(long)]
    pub migrate: bool,
    /// Explicit database connection URL for `--migrate`.
    #[arg(long)]
    pub database_url: Option<String>,
    /// Project directory override.
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

/// Project lifecycle commands (`new`, `serve`, `build`, `start`).
#[derive(Debug, Subcommand)]
pub enum LifecycleCommand {
    /// Scaffold a new Veyrheim API project.
    New {
        /// Cargo package name (e.g. `my-store-api`).
        name: Option<String>,
        /// Target project directory (defaults to `./<kebab-name>`).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Name of the starter resource (defaults to `Item`).
        #[arg(long)]
        resource: Option<String>,
        /// Database backend (`none`, `sqlite`, `postgres`, or `mysql`).
        #[arg(long)]
        db: Option<String>,
        /// Compatibility alias for `--db sqlite`.
        #[arg(long)]
        orm: bool,
        /// Default HTTP listening port in `src/main.rs`.
        #[arg(long)]
        port: Option<u16>,
        /// Overwrite existing files if present.
        #[arg(long)]
        force: bool,
    },

    /// Run the development server with optional hot reload.
    #[command(visible_alias = "dev")]
    Serve(Box<ServeArgs>),

    /// Build the application binary and optionally export its OpenAPI 3.1 spec.
    Build(Box<BuildArgs>),

    /// Run the compiled production binary.
    Start(Box<StartArgs>),
}

/// Arguments for `veyrheim route:list`.
#[derive(Debug, Args)]
pub struct RouteListArgs {
    /// Filter by HTTP method (e.g. `GET`, `POST`).
    #[arg(long)]
    pub method: Option<String>,
    /// Filter by owning resource short name.
    #[arg(long)]
    pub resource: Option<String>,
    /// Filter by path substring.
    #[arg(long)]
    pub path: Option<String>,
    /// Filter by route kind.
    #[arg(long)]
    pub kind: Option<String>,
    /// Exclude framework and documentation routes.
    #[arg(long)]
    pub api_only: bool,
    /// Output format (`table` or `json`).
    #[arg(long, default_value = "table")]
    pub format: String,
    /// Application introspection options.
    #[command(flatten)]
    pub inspect: InspectArgs,
}

/// Inspection, debugging, export, and cache commands.
#[derive(Debug, Subcommand)]
pub enum InspectCommand {
    /// List all mounted HTTP routes.
    #[command(
        name = "route:list",
        visible_aliases = ["route-list", "debug:router", "debug-router"]
    )]
    RouteList(Box<RouteListArgs>),

    /// Match an HTTP method and path against mounted routes.
    #[command(
        name = "route:match",
        visible_aliases = ["route-match", "router:match", "router-match"]
    )]
    RouteMatch {
        /// HTTP method (e.g. `GET`, `POST`).
        method: String,
        /// Request path (e.g. `/api/books/123`).
        path: String,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Inspect registered API resources, properties, operations, and filters.
    #[command(name = "debug:resource", visible_alias = "debug-resource")]
    DebugResource {
        /// Optional resource short name to inspect in detail.
        name: Option<String>,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Inspect authenticator, voters, and resource/operation security expressions.
    #[command(name = "debug:security", visible_alias = "debug-security")]
    DebugSecurity {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Inspect container state, lifecycle hooks, and handler bindings.
    #[command(
        name = "debug:state",
        visible_aliases = ["debug-state", "debug:container", "debug-container"]
    )]
    DebugState {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Export the OpenAPI 3.1 JSON specification.
    #[command(
        name = "openapi:export",
        visible_aliases = ["openapi-export", "api:openapi:export"]
    )]
    OpenApiExport {
        /// Output file path, or `-` to print to stdout.
        #[arg(short, long, default_value = "-")]
        output: String,
        /// Emit compact single-line JSON instead of pretty-printed JSON.
        #[arg(long)]
        compact: bool,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Export the Hydra `ApiDocumentation` JSON-LD document.
    #[command(
        name = "hydra:export",
        visible_aliases = ["hydra-export", "api:hydra:export"]
    )]
    HydraExport {
        /// Output file path, or `-` to print to stdout.
        #[arg(short, long, default_value = "-")]
        output: String,
        /// Emit compact single-line JSON instead of pretty-printed JSON.
        #[arg(long)]
        compact: bool,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Purge HTTP cache entries by IRI.
    #[command(
        name = "cache:purge",
        visible_aliases = ["cache-purge", "cache:clear", "cache-clear"]
    )]
    CachePurge {
        /// One or more IRIs to purge (e.g. `/api/books/1`).
        #[arg(required = true)]
        iris: Vec<String>,
        /// Optional reverse-proxy URL for direct HTTP `BAN` purging.
        #[arg(long)]
        url: Option<String>,
        /// HTTP header carrying the escaped IRI regex on `BAN` requests.
        #[arg(long, default_value = "Veyrheim-Ban-Regex")]
        ban_header: String,
        /// Cargo workspace package name override.
        #[arg(short = 'p', long)]
        package: Option<String>,
        /// Cargo binary target name override.
        #[arg(long)]
        bin: Option<String>,
        /// Project directory override.
        #[arg(long)]
        project_dir: Option<PathBuf>,
    },
}

/// Arguments for `veyrheim make:resource`.
#[derive(Debug, Args)]
pub struct MakeResourceArgs {
    /// Resource struct name in `PascalCase` (e.g. `Article`).
    pub name: Option<String>,
    /// Explicit collection base path (defaults to `/<plural-kebab-name>`).
    #[arg(long)]
    pub path: Option<String>,
    /// Parent source directory where `<snake_name>/` will be created.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Primary identifier type: `uuid` (UUID v7), `i32`, or `string`.
    #[arg(long)]
    pub id_type: Option<String>,
    /// Comma-separated operations (`get,get_collection,post,put,patch,delete`).
    #[arg(long)]
    pub operations: Option<String>,
    /// Comma-separated field definitions (`title:String,pages:i32,summary:Option<String>`).
    #[arg(long)]
    pub fields: Option<String>,
    /// Optional resource-level security expression (e.g. `is_granted('ROLE_USER')`).
    #[arg(long)]
    pub security: Option<String>,
    /// Generate ORM entity, mapper, and `veyrheim::orm` provider/processor skeletons.
    #[arg(long)]
    pub orm: bool,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
    /// Skip automatic `src/lib.rs` wiring.
    #[arg(long)]
    pub no_wire: bool,
}

/// Arguments for `veyrheim make:entity`.
#[derive(Debug, Args)]
pub struct MakeEntityArgs {
    /// Entity name in `PascalCase` (e.g. `Article`).
    pub name: Option<String>,
    /// Explicit SQL table name (defaults to plural `snake_case`).
    #[arg(long)]
    pub table: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Primary key type (`uuid`, `i32`, or `string`).
    #[arg(long)]
    pub id_type: Option<String>,
    /// Comma-separated column definitions (`title:String,pages:i32`).
    #[arg(long)]
    pub fields: Option<String>,
    /// Target entities for `belongs_to` relations (repeatable).
    #[arg(long = "belongs-to")]
    pub belongs_to: Vec<String>,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:provider`.
#[derive(Debug, Args)]
pub struct MakeProviderArgs {
    /// Optional explicit provider struct name.
    pub name: Option<String>,
    /// Target resource name in `PascalCase`.
    #[arg(long)]
    pub resource: Option<String>,
    /// Provider kind (`item`, `collection`, or `subresource`).
    #[arg(long)]
    pub kind: Option<String>,
    /// Optional URI variable name for subresource providers.
    #[arg(long)]
    pub uri_var: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Injected state field name (e.g. `db` or `store`).
    #[arg(long)]
    pub state: Option<String>,
    /// Use `DatabaseConnection` as the injected state type.
    #[arg(long)]
    pub orm: bool,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:processor`.
#[derive(Debug, Args)]
pub struct MakeProcessorArgs {
    /// Optional explicit processor struct name.
    pub name: Option<String>,
    /// Target resource name in `PascalCase`.
    #[arg(long)]
    pub resource: Option<String>,
    /// Processor kind (`create`, `update`, `delete`, `custom`, or `messenger`).
    #[arg(long)]
    pub kind: Option<String>,
    /// Custom input DTO type name.
    #[arg(long)]
    pub input: Option<String>,
    /// Custom output DTO type name.
    #[arg(long)]
    pub output: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Injected state field name (e.g. `db` or `store`).
    #[arg(long)]
    pub state: Option<String>,
    /// Use `DatabaseConnection` as the injected state type.
    #[arg(long)]
    pub orm: bool,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:seeder`.
#[derive(Debug, Args)]
pub struct MakeSeederArgs {
    /// Seeder name (e.g. `Books`).
    pub name: String,
    /// Generate a SQL seed script under `seeds/`.
    #[arg(long)]
    pub sql: bool,
    /// Generate a Rust seeder module under `src/seeders/`.
    #[arg(long)]
    pub rust: bool,
    /// Optional table name hint.
    #[arg(long)]
    pub table: Option<String>,
    /// Project directory override.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Optional explicit seeds directory.
    #[arg(long)]
    pub seeds_dir: Option<PathBuf>,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:mapper`.
#[derive(Debug, Args)]
pub struct MakeMapperArgs {
    /// Resource name in `PascalCase` (e.g. `Article`).
    pub name: String,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Comma-separated field definitions.
    #[arg(long)]
    pub fields: Option<String>,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:dto`.
#[derive(Debug, Args)]
pub struct MakeDtoArgs {
    /// Base DTO name in `PascalCase` (e.g. `Discount`).
    pub name: String,
    /// DTO kind (`input`, `output`, or `both`).
    #[arg(long, default_value = "both")]
    pub kind: String,
    /// Comma-separated field definitions.
    #[arg(long)]
    pub fields: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:voter`.
#[derive(Debug, Args)]
pub struct MakeVoterArgs {
    /// Voter struct name in `PascalCase` (e.g. `BookOwnerVoter`).
    pub name: String,
    /// Optional target resource short name.
    #[arg(long)]
    pub resource: Option<String>,
    /// Security attribute checked by `supports`.
    #[arg(long, default_value = "RESOURCE_EDIT")]
    pub attribute: String,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
    /// Skip automatic `src/lib.rs` wiring.
    #[arg(long)]
    pub no_wire: bool,
}

/// Arguments for `veyrheim make:authenticator`.
#[derive(Debug, Args)]
pub struct MakeAuthenticatorArgs {
    /// Authenticator struct name in `PascalCase`.
    pub name: Option<String>,
    /// Authentication scheme (`jwt`, `api-key`, or `bearer`).
    #[arg(long)]
    pub kind: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
    /// Skip automatic `src/lib.rs` wiring.
    #[arg(long)]
    pub no_wire: bool,
}

/// Arguments for `veyrheim make:hook`.
#[derive(Debug, Args)]
pub struct MakeHookArgs {
    /// Hook struct name in `PascalCase` (e.g. `AuditHook`).
    pub name: String,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
    /// Skip automatic `src/lib.rs` wiring.
    #[arg(long)]
    pub no_wire: bool,
}

/// Arguments for `veyrheim make:filter`.
#[derive(Debug, Args)]
pub struct MakeFilterArgs {
    /// Filter struct name in `PascalCase` (e.g. `RecentBooksFilter`).
    pub name: String,
    /// Query parameter name advertised in OpenAPI and `hydra:search`.
    #[arg(long, default_value = "q")]
    pub param: String,
    /// Parsed Rust value type.
    #[arg(long, default_value = "String")]
    pub value_type: String,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:test`.
#[derive(Debug, Args)]
pub struct MakeTestArgs {
    /// Resource name in `PascalCase` (e.g. `Article`).
    pub resource: String,
    /// Optional explicit base route path.
    #[arg(long)]
    pub path: Option<String>,
    /// Output directory for integration tests.
    #[arg(long, default_value = "tests")]
    pub dir: PathBuf,
    /// Include ORM test bootstrap comments.
    #[arg(long)]
    pub orm: bool,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:migration`.
#[derive(Debug, Args)]
pub struct MakeMigrationArgs {
    /// Migration name (e.g. `create_books`).
    pub name: String,
    /// Migrations directory override.
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Project directory override.
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
    /// Cargo workspace package name override.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
}

/// Scaffolding and code-generation `make:*` commands.
#[derive(Debug, Subcommand)]
pub enum MakeCommand {
    /// Generate a vertical resource slice (pure API contract + explicit providers/processors).
    #[command(name = "make:resource", visible_alias = "make-resource")]
    MakeResource(Box<MakeResourceArgs>),

    /// Generate a `SeaORM` entity module.
    #[command(name = "make:entity", visible_alias = "make-entity")]
    MakeEntity(Box<MakeEntityArgs>),

    /// Generate an explicit `BidirectionalMapper` between entity and resource.
    #[command(name = "make:mapper", visible_alias = "make-mapper")]
    MakeMapper(Box<MakeMapperArgs>),

    /// Generate a state provider skeleton (`ItemProvider` or `CollectionProvider`).
    #[command(name = "make:provider", visible_alias = "make-provider")]
    MakeProvider(Box<MakeProviderArgs>),

    /// Generate a state processor skeleton (`Processor`).
    #[command(name = "make:processor", visible_alias = "make-processor")]
    MakeProcessor(Box<MakeProcessorArgs>),

    /// Generate a request or response DTO module.
    #[command(name = "make:dto", visible_alias = "make-dto")]
    MakeDto(Box<MakeDtoArgs>),

    /// Generate a `SecurityVoter` skeleton.
    #[command(name = "make:voter", visible_alias = "make-voter")]
    MakeVoter(Box<MakeVoterArgs>),

    /// Generate an `Authenticator` skeleton (`jwt`, `api-key`, or `bearer`).
    #[command(name = "make:authenticator", visible_alias = "make-authenticator")]
    MakeAuthenticator(Box<MakeAuthenticatorArgs>),

    /// Generate a `LifecycleHook` skeleton.
    #[command(name = "make:hook", visible_alias = "make-hook")]
    MakeHook(Box<MakeHookArgs>),

    /// Generate a `CustomFilter` skeleton.
    #[command(name = "make:filter", visible_alias = "make-filter")]
    MakeFilter(Box<MakeFilterArgs>),

    /// Generate a `veyrheim_test::TestClient` integration test skeleton.
    #[command(name = "make:test", visible_alias = "make-test")]
    MakeTest(Box<MakeTestArgs>),

    /// Generate a SQL or Rust database seeder.
    #[command(name = "make:seeder", visible_alias = "make-seeder")]
    MakeSeeder(Box<MakeSeederArgs>),

    /// Generate a new timestamped SQL migration file.
    #[command(name = "make:migration", visible_alias = "make-migration")]
    MakeMigration(Box<MakeMigrationArgs>),
}

/// Database management commands (`db:*`).
#[derive(Debug, Subcommand)]
pub enum DatabaseCommand {
    /// Create the configured database.
    #[command(name = "db:create", visible_alias = "db-create")]
    DbCreate {
        /// Succeed without error if the database already exists.
        #[arg(long)]
        if_not_exists: bool,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Drop the configured database.
    #[command(name = "db:drop", visible_alias = "db-drop")]
    DbDrop {
        /// Confirm destructive database removal.
        #[arg(long)]
        force: bool,
        /// Succeed without error if the database does not exist.
        #[arg(long)]
        if_exists: bool,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Execute an ad-hoc SQL query against the configured database.
    #[command(name = "db:query", visible_alias = "db-query")]
    DbQuery {
        /// SQL query string to execute.
        sql: String,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Run SQL database seeders.
    #[command(name = "db:seed", visible_alias = "db-seed")]
    DbSeed {
        /// Seeds directory override (defaults to `<project>/seeds`).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Run a single specific SQL seed file.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Validate live database schema against `SeaORM` entities.
    #[command(
        name = "db:schema:validate",
        visible_aliases = ["db-schema-validate", "schema:validate"]
    )]
    DbSchemaValidate {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },
}

/// SQL migration commands (`migrations:*`).
#[derive(Debug, Subcommand)]
pub enum MigrationsCommand {
    /// Generate a new timestamped SQL migration file.
    #[command(
        name = "migrations:generate",
        visible_aliases = ["migrations-generate", "migration:generate"]
    )]
    MigrationsGenerate {
        /// Migration name (e.g. `create_books`).
        name: String,
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Project directory override.
        #[arg(long)]
        project_dir: Option<PathBuf>,
        /// Cargo workspace package name override.
        #[arg(short = 'p', long)]
        package: Option<String>,
    },

    /// Generate a migration from `SeaORM` entity schema diff against the database.
    #[command(
        name = "migrations:diff",
        visible_aliases = ["migrations-diff", "migration:diff"]
    )]
    MigrationsDiff {
        /// Optional migration name (defaults to `schema_diff`).
        name: Option<String>,
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Print generated SQL without writing a migration file.
        #[arg(long)]
        dry_run: bool,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Apply pending database migrations.
    #[command(
        name = "migrations:migrate",
        visible_aliases = ["migrations-migrate", "migration:up"]
    )]
    MigrationsMigrate {
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Maximum number of pending migrations to apply.
        #[arg(long)]
        steps: Option<usize>,
        /// Preview SQL without modifying the database.
        #[arg(long)]
        dry_run: bool,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Roll back applied database migrations.
    #[command(
        name = "migrations:rollback",
        visible_aliases = ["migrations-rollback", "migration:down"]
    )]
    MigrationsRollback {
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Number of migrations to roll back.
        #[arg(long, default_value_t = 1)]
        steps: usize,
        /// Preview rollback SQL without modifying the database.
        #[arg(long)]
        dry_run: bool,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Show applied, pending, and drifted migrations.
    #[command(
        name = "migrations:status",
        visible_aliases = ["migrations-status", "migration:status"]
    )]
    MigrationsStatus {
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table")]
        format: String,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },

    /// Drop all tables and re-apply all migrations.
    #[command(
        name = "migrations:fresh",
        visible_aliases = ["migrations-fresh", "migration:fresh"]
    )]
    MigrationsFresh {
        /// Migrations directory override.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Confirm destructive table drop.
        #[arg(long)]
        force: bool,
        /// Run SQL seeders after re-applying migrations.
        #[arg(long)]
        seed: bool,
        /// Seeds directory override when `--seed` is enabled.
        #[arg(long)]
        seeds_dir: Option<PathBuf>,
        /// Database connection options.
        #[command(flatten)]
        db: DbArgs,
    },
}

/// Arguments for `veyrheim generate:ts`.
#[derive(Debug, Args)]
pub struct GenerateTsArgs {
    /// Path to an OpenAPI 3.1 JSON file or `http://`/`https://` URL. When omitted, introspects the current project.
    #[arg(short, long)]
    pub input: Option<String>,
    /// Output `.ts` file path, or `-` to print to stdout.
    #[arg(short, long, default_value = "-")]
    pub output: String,
    /// Generated TypeScript client class name.
    #[arg(long, default_value = "ApiClient")]
    pub client_name: String,
    /// Emit only TypeScript interfaces/types without the `fetch` client class.
    #[arg(long)]
    pub types_only: bool,
    /// Cargo workspace package name override when `--input` is omitted.
    #[arg(short = 'p', long)]
    pub package: Option<String>,
    /// Cargo binary target name override when `--input` is omitted.
    #[arg(long)]
    pub bin: Option<String>,
    /// Use static source analysis when `--input` is omitted.
    #[arg(long)]
    pub static_only: bool,
    /// Project directory override when `--input` is omitted.
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

/// Client code generation commands (`generate:*`).
#[derive(Debug, Subcommand)]
pub enum CodegenCommand {
    /// Generate TypeScript interfaces and a typed JSON-LD / Hydra client from OpenAPI 3.1.
    #[command(name = "generate:ts", visible_alias = "generate-ts")]
    GenerateTs(Box<GenerateTsArgs>),
}

/// Executes a parsed [`Cli`] command and returns its rendered output.
///
/// # Errors
///
/// Returns an error if input parsing, project discovery, introspection, database operations,
/// scaffolding, or file I/O fails.
pub async fn execute(cli: Cli) -> Result<String> {
    Box::pin(execute_inner(cli)).await
}

async fn execute_inner(cli: Cli) -> Result<String> {
    let no_interaction = cli.no_interaction;
    match cli.command {
        Command::General(cmd) => Box::pin(dispatch_general(*cmd)).await,
        Command::Lifecycle(cmd) => Box::pin(dispatch_lifecycle(*cmd, no_interaction)).await,
        Command::Inspect(cmd) => Box::pin(dispatch_inspect(*cmd)).await,
        Command::Make(cmd) => dispatch_make(*cmd, no_interaction),
        Command::Database(cmd) => Box::pin(dispatch_db(*cmd)).await,
        Command::Migrations(cmd) => Box::pin(dispatch_migrations(*cmd)).await,
        Command::Codegen(cmd) => Box::pin(dispatch_codegen(*cmd)).await,
    }
}

async fn dispatch_general(cmd: GeneralCommand) -> Result<String> {
    match cmd {
        GeneralCommand::List => Ok(run_list()),
        GeneralCommand::About { format, inspect } => Box::pin(run_about(&format, &inspect)).await,
        GeneralCommand::Doctor {
            format,
            database_url,
            inspect,
        } => Box::pin(run_doctor(&format, database_url.as_deref(), &inspect)).await,
        GeneralCommand::Completions { shell } => {
            let parsed = CompletionShell::parse(&shell)?;
            let mut cmd = Cli::command();
            Ok(generate_completions(parsed, &mut cmd, "veyrheim"))
        }
    }
}

async fn dispatch_codegen(cmd: CodegenCommand) -> Result<String> {
    match cmd {
        CodegenCommand::GenerateTs(args) => {
            let GenerateTsArgs {
                input,
                output,
                client_name,
                types_only,
                package,
                bin,
                static_only,
                project_dir,
            } = *args;
            Box::pin(run_generate_ts(
                input.as_deref(),
                &output,
                client_name,
                types_only,
                &InspectArgs {
                    url: None,
                    package,
                    bin,
                    static_only,
                    no_build: false,
                    project_dir,
                },
            ))
            .await
        }
    }
}

async fn run_about(format: &str, inspect: &InspectArgs) -> Result<String> {
    let fmt = OutputFormat::parse(format)?;
    let project =
        ProjectContext::discover(inspect.project_dir.as_deref(), inspect.package.as_deref()).ok();
    let inspected = match project.as_ref() {
        Some(proj) => inspect_project(proj, &inspect.to_options()).await.ok(),
        None => None,
    };
    let warnings = inspected
        .as_ref()
        .map_or(&[][..], |r| r.warnings.as_slice());
    let db_redacted = project
        .as_ref()
        .and_then(|p| p.database_url.as_deref())
        .map(redact_database_url);
    render_about(
        project.as_ref(),
        inspected.as_ref().map(|r| &r.manifest),
        warnings,
        db_redacted.as_deref(),
        fmt,
    )
}

async fn run_doctor(
    format: &str,
    database_url: Option<&str>,
    inspect: &InspectArgs,
) -> Result<String> {
    let fmt = OutputFormat::parse(format)?;
    let project =
        ProjectContext::discover(inspect.project_dir.as_deref(), inspect.package.as_deref()).ok();
    let inspect_outcome: Option<Result<InspectResult, String>> = match project.as_ref() {
        Some(proj) => Some(
            inspect_project(proj, &inspect.to_options())
                .await
                .map_err(|e| format!("{e:#}")),
        ),
        None => None,
    };
    let effective_db_url = database_url
        .map(ToOwned::to_owned)
        .or_else(|| project.as_ref().and_then(|p| p.database_url.clone()));

    let db_check = match effective_db_url.as_deref() {
        Some(url) => Some(test_connection(url).await.map_err(|e| format!("{e:#}"))),
        None => None,
    };

    let migration_check = match (effective_db_url.as_deref(), project.as_ref()) {
        (Some(url), Some(proj)) if proj.migrations_dir.is_dir() => Some(
            migration_status(url, &proj.migrations_dir)
                .await
                .map(|r| format!("{} applied, {} pending", r.applied_count, r.pending_count))
                .map_err(|e| format!("{e:#}")),
        ),
        _ => None,
    };

    let inspect_ref = inspect_outcome
        .as_ref()
        .map(|res| res.as_ref().map_err(Clone::clone));
    let checks = build_doctor_checks(project.as_ref(), inspect_ref, db_check, migration_check);
    let (report, all_ok) = render_doctor_report(&checks, fmt)?;
    if all_ok {
        Ok(report)
    } else {
        bail!("{report}")
    }
}

#[allow(clippy::too_many_lines)]
async fn dispatch_lifecycle(cmd: LifecycleCommand, no_interaction: bool) -> Result<String> {
    match cmd {
        LifecycleCommand::New {
            name,
            dir,
            resource,
            db,
            orm,
            port,
            force,
        } => {
            let mut prompter = TerminalPrompter::detect(no_interaction);
            let spec = resolve_new_project_interactive(
                &mut prompter,
                name,
                dir,
                resource,
                db,
                orm,
                port,
                force,
            )?;
            let written = create_project_for_spec(&spec)?;
            Ok(format!(
                "Created Veyrheim project `{}` in `{}` ({} files).\nNext steps:\n  cd {}\n  cargo test\n  cargo run",
                to_kebab_case(&spec.name),
                spec.destination.display(),
                written.len(),
                spec.destination.display()
            ))
        }
        LifecycleCommand::Serve(args) => {
            let ServeArgs {
                host,
                port,
                no_watch,
                open,
                open_path,
                package,
                bin,
                release,
                watch_paths,
                debounce_ms,
                project_dir,
            } = *args;
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref())?;
            Box::pin(run_serve(
                &project,
                &ServeOptions {
                    host,
                    port,
                    watch: !no_watch,
                    open,
                    open_path,
                    package,
                    bin,
                    release,
                    watch_paths,
                    debounce_ms,
                },
            ))
            .await
        }
        LifecycleCommand::Build(args) => {
            let BuildArgs {
                debug,
                package,
                bin,
                target,
                features,
                all_features,
                dump_openapi,
                project_dir,
            } = *args;
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref())?;
            Box::pin(run_build(
                &project,
                &BuildOptions {
                    release: !debug,
                    package,
                    bin,
                    target,
                    features,
                    all_features,
                    dump_openapi,
                },
            ))
            .await
        }
        LifecycleCommand::Start(args) => {
            let StartArgs {
                host,
                port,
                package,
                bin,
                debug,
                build,
                migrate,
                database_url,
                project_dir,
            } = *args;
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref())?;
            if migrate {
                let url = resolve_database_url(database_url.as_deref(), Some(&project))?;
                let _ = Box::pin(migrate_up(&url, &project.migrations_dir, None, false)).await?;
            }
            Box::pin(run_start(
                &project,
                &StartOptions {
                    host,
                    port,
                    package,
                    bin,
                    debug,
                    build_if_missing: build,
                },
            ))
            .await
        }
    }
}

async fn dispatch_inspect(cmd: InspectCommand) -> Result<String> {
    match cmd {
        InspectCommand::RouteList(args) => {
            let RouteListArgs {
                method,
                resource,
                path,
                kind,
                api_only,
                format,
                inspect,
            } = *args;
            let fmt = OutputFormat::parse(&format)?;
            let inspected = introspect(&inspect).await?;
            render_route_list(
                &inspected.manifest,
                &RouteListFilter {
                    method,
                    resource,
                    path,
                    kind,
                    include_framework: !api_only,
                },
                fmt,
            )
        }
        InspectCommand::RouteMatch {
            method,
            path,
            format,
            inspect,
        } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected = introspect(&inspect).await?;
            let matched = match_route(&inspected.manifest, &method, &path);
            render_route_match(&matched, fmt)
        }
        InspectCommand::DebugResource {
            name,
            format,
            inspect,
        } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected = introspect(&inspect).await?;
            render_debug_resource(&inspected.manifest, name.as_deref(), fmt)
        }
        InspectCommand::DebugSecurity { format, inspect } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected = introspect(&inspect).await?;
            render_debug_security(&inspected.manifest, fmt)
        }
        InspectCommand::DebugState { format, inspect } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected = introspect(&inspect).await?;
            render_debug_state(&inspected.manifest, fmt)
        }
        InspectCommand::OpenApiExport {
            output,
            compact,
            inspect,
        } => {
            let inspected = introspect(&inspect).await?;
            export_openapi(&inspected.manifest, &output, !compact)
        }
        InspectCommand::HydraExport {
            output,
            compact,
            inspect,
        } => {
            let inspected = introspect(&inspect).await?;
            export_hydra(&inspected.manifest, &output, !compact)
        }
        InspectCommand::CachePurge {
            iris,
            url,
            ban_header,
            package,
            bin,
            project_dir,
        } => {
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref()).ok();
            run_cache_purge(
                project.as_ref(),
                &CachePurgeOptions {
                    iris,
                    url,
                    ban_header,
                    package,
                    bin,
                },
            )
            .await
        }
    }
}

#[allow(clippy::too_many_lines)]
fn dispatch_make(cmd: MakeCommand, no_interaction: bool) -> Result<String> {
    let mut prompter = TerminalPrompter::detect(no_interaction);
    match cmd {
        MakeCommand::MakeResource(args) => {
            let MakeResourceArgs {
                name,
                path,
                dir,
                id_type,
                operations,
                fields,
                security,
                orm,
                force,
                no_wire,
            } = *args;
            let orm_opt = if orm {
                Some(true)
            } else if prompter.is_interactive() {
                None
            } else {
                Some(false)
            };
            let (opts, resolved_security) = resolve_resource_options_interactive(
                &mut prompter,
                name,
                path,
                dir,
                id_type,
                operations,
                fields,
                orm_opt,
                security,
                force,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let snake = to_snake_case(&pascal);
            let written = create_resource_with_security(&opts, resolved_security.as_deref())?;
            let wire = maybe_wire(
                &opts.dir,
                WireItem::Resource {
                    mod_name: snake.clone(),
                    struct_name: pascal.clone(),
                    store_type: (!opts.orm).then(|| format!("{snake}::store::{pascal}Store")),
                },
                no_wire,
            )?;
            Ok(format_make_resource_summary(
                &pascal,
                &snake,
                opts.orm,
                &written,
                wire.as_ref(),
            ))
        }
        MakeCommand::MakeEntity(args) => {
            let MakeEntityArgs {
                name,
                table,
                dir,
                id_type,
                fields,
                belongs_to,
                force,
            } = *args;
            let opts = resolve_entity_interactive(
                &mut prompter,
                name,
                table,
                dir,
                id_type,
                fields,
                belongs_to,
                force,
            )?;
            Ok(create_entity(&opts)?.summary)
        }
        MakeCommand::MakeMapper(args) => {
            let MakeMapperArgs {
                name,
                dir,
                fields,
                force,
            } = *args;
            let parsed_fields = parse_optional_fields(fields.as_deref())?;
            Ok(create_mapper(&MakeMapperOptions {
                name,
                dir,
                fields: parsed_fields,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeProvider(args) => {
            let MakeProviderArgs {
                name,
                resource,
                kind,
                uri_var,
                dir,
                state,
                orm,
                force,
            } = *args;
            let state_type = orm.then(|| "DatabaseConnection".to_owned());
            let opts = resolve_provider_interactive(
                &mut prompter,
                resource,
                kind,
                name,
                uri_var,
                dir,
                state,
                state_type,
                force,
            )?;
            Ok(create_provider(&opts)?.summary)
        }
        MakeCommand::MakeProcessor(args) => {
            let MakeProcessorArgs {
                name,
                resource,
                kind,
                input,
                output,
                dir,
                state,
                orm,
                force,
            } = *args;
            let state_type = orm.then(|| "DatabaseConnection".to_owned());
            let opts = resolve_processor_interactive(
                &mut prompter,
                resource,
                kind,
                name,
                input,
                output,
                dir,
                state,
                state_type,
                force,
            )?;
            Ok(create_processor(&opts)?.summary)
        }
        MakeCommand::MakeDto(args) => {
            let MakeDtoArgs {
                name,
                kind,
                fields,
                dir,
                force,
            } = *args;
            let parsed_kind = DtoKind::parse(&kind)?;
            let parsed_fields = parse_optional_fields(fields.as_deref())?;
            Ok(create_dto(&MakeDtoOptions {
                name,
                resource: None,
                kind: parsed_kind,
                fields: parsed_fields,
                dir,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeVoter(args) => {
            let MakeVoterArgs {
                name,
                resource,
                attribute,
                dir,
                force,
                no_wire,
            } = *args;
            Ok(create_voter(&MakeVoterOptions {
                name,
                resource,
                attribute,
                dir,
                no_wire,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeAuthenticator(args) => {
            let MakeAuthenticatorArgs {
                name,
                kind,
                dir,
                force,
                no_wire,
            } = *args;
            let opts =
                resolve_authenticator_interactive(&mut prompter, name, kind, dir, no_wire, force)?;
            Ok(create_authenticator(&opts)?.summary)
        }
        MakeCommand::MakeHook(args) => {
            let MakeHookArgs {
                name,
                dir,
                force,
                no_wire,
            } = *args;
            Ok(create_hook(&MakeHookOptions {
                name,
                dir,
                no_wire,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeFilter(args) => {
            let MakeFilterArgs {
                name,
                param,
                value_type,
                dir,
                force,
            } = *args;
            Ok(create_filter(&MakeFilterOptions {
                name,
                param,
                value_type,
                dir,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeTest(args) => {
            let MakeTestArgs {
                resource,
                path,
                dir,
                orm,
                force,
            } = *args;
            let discovered = ProjectContext::discover(dir.parent(), None).ok();
            let crate_name = discovered
                .as_ref()
                .and_then(|p| p.package_name.clone())
                .unwrap_or_else(|| "my_api".to_owned());
            let use_orm = orm || discovered.is_some_and(|p| p.has_orm);
            Ok(create_test(&MakeTestOptions {
                resource,
                crate_name,
                path,
                dir,
                orm: use_orm,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeSeeder(args) => {
            let MakeSeederArgs {
                name,
                sql,
                rust,
                table,
                dir,
                seeds_dir,
                force,
            } = *args;
            let format = match (sql, rust) {
                (true, true) => SeederFormat::Both,
                (false, true) => SeederFormat::Rust,
                _ => SeederFormat::Sql,
            };
            let project_dir = dir
                .or_else(|| {
                    seeds_dir
                        .as_deref()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                })
                .or_else(|| ProjectContext::discover(None, None).ok().map(|p| p.root))
                .unwrap_or_else(|| PathBuf::from("."));
            Ok(create_seeder(&MakeSeederOptions {
                name,
                table,
                format,
                project_dir,
                timestamp: None,
                force,
            })?
            .summary)
        }
        MakeCommand::MakeMigration(args) => {
            let MakeMigrationArgs {
                name,
                dir,
                project_dir,
                package,
            } = *args;
            run_generate_migration(
                &name,
                dir.as_deref(),
                project_dir.as_deref(),
                package.as_deref(),
            )
        }
    }
}

async fn dispatch_db(cmd: DatabaseCommand) -> Result<String> {
    match cmd {
        DatabaseCommand::DbCreate { if_not_exists, db } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            Box::pin(create_database(&url, if_not_exists)).await
        }
        DatabaseCommand::DbDrop {
            force,
            if_exists,
            db,
        } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            Box::pin(drop_database(&url, force, if_exists)).await
        }
        DatabaseCommand::DbQuery { sql, format, db } => {
            let fmt = OutputFormat::parse(&format)?;
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            Box::pin(run_query(&url, &sql, fmt)).await
        }
        DatabaseCommand::DbSeed { dir, file, db } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let seeds_dir = dir.unwrap_or_else(|| {
                project
                    .as_ref()
                    .map_or_else(|| PathBuf::from("seeds"), |p| p.root.join("seeds"))
            });
            Box::pin(run_seeds(&url, &seeds_dir, file.as_deref())).await
        }
        DatabaseCommand::DbSchemaValidate { format, db } => {
            let fmt = OutputFormat::parse(&format)?;
            let project =
                ProjectContext::discover(db.project_dir.as_deref(), db.package.as_deref())?;
            let url = resolve_database_url(db.database_url.as_deref(), Some(&project))?;
            let (report, is_valid) = Box::pin(validate_schema(&project, &url, fmt)).await?;
            if is_valid {
                Ok(report)
            } else {
                bail!("{report}")
            }
        }
    }
}

async fn dispatch_migrations(cmd: MigrationsCommand) -> Result<String> {
    match cmd {
        MigrationsCommand::MigrationsGenerate {
            name,
            dir,
            project_dir,
            package,
        } => run_generate_migration(
            &name,
            dir.as_deref(),
            project_dir.as_deref(),
            package.as_deref(),
        ),
        MigrationsCommand::MigrationsDiff {
            name,
            dir,
            dry_run,
            db,
        } => {
            let mut project =
                ProjectContext::discover(db.project_dir.as_deref(), db.package.as_deref())?;
            if let Some(migrations_dir) = dir {
                project.migrations_dir = migrations_dir;
            }
            let url = resolve_database_url(db.database_url.as_deref(), Some(&project))?;
            Box::pin(generate_diff_migration(
                &project,
                &url,
                name.as_deref(),
                dry_run,
            ))
            .await
        }
        MigrationsCommand::MigrationsMigrate {
            dir,
            steps,
            dry_run,
            db,
        } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let migrations_dir = resolve_migrations_dir(dir.as_deref(), project.as_ref());
            let report = Box::pin(migrate_up(&url, &migrations_dir, steps, dry_run)).await?;
            Ok(format_migration_run_report("Applied", &report))
        }
        MigrationsCommand::MigrationsRollback {
            dir,
            steps,
            dry_run,
            db,
        } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let migrations_dir = resolve_migrations_dir(dir.as_deref(), project.as_ref());
            let report = Box::pin(migrate_down(&url, &migrations_dir, steps, dry_run)).await?;
            Ok(format_migration_run_report("Rolled back", &report))
        }
        MigrationsCommand::MigrationsStatus { dir, format, db } => {
            let fmt = OutputFormat::parse(&format)?;
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let migrations_dir = resolve_migrations_dir(dir.as_deref(), project.as_ref());
            let report = Box::pin(migration_status(&url, &migrations_dir)).await?;
            render_migration_status(&report, fmt)
        }
        MigrationsCommand::MigrationsFresh {
            dir,
            force,
            seed,
            seeds_dir,
            db,
        } => {
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let migrations_dir = resolve_migrations_dir(dir.as_deref(), project.as_ref());
            let effective_seeds = if seed {
                Some(seeds_dir.unwrap_or_else(|| {
                    project
                        .as_ref()
                        .map_or_else(|| PathBuf::from("seeds"), |p| p.root.join("seeds"))
                }))
            } else {
                None
            };
            Box::pin(migrate_fresh(
                &url,
                &migrations_dir,
                force,
                effective_seeds.as_deref(),
            ))
            .await
        }
    }
}

async fn run_generate_ts(
    input: Option<&str>,
    output: &str,
    client_name: String,
    types_only: bool,
    inspect: &InspectArgs,
) -> Result<String> {
    let openapi = if let Some(src) = input {
        load_openapi_json(src).await?
    } else {
        let inspected = introspect(inspect).await?;
        inspected.manifest.openapi.ok_or_else(|| {
            anyhow::anyhow!(
                "OpenAPI specification is not available on the inspected application; pass `--input <file-or-url>`"
            )
        })?
    };
    let ts = generate_typescript_from_openapi(
        &openapi,
        &TsCodegenOptions {
            client_name,
            types_only,
        },
    )?;
    if output == "-" {
        return Ok(ts);
    }
    let out_path = PathBuf::from(output);
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("create directory `{}`", parent.display()))?;
    }
    fs::write(&out_path, &ts)
        .with_context(|| format!("write TypeScript output `{}`", out_path.display()))?;
    Ok(format!(
        "Generated TypeScript client and types at `{}` ({} bytes).",
        out_path.display(),
        ts.len()
    ))
}

async fn introspect(args: &InspectArgs) -> Result<InspectResult> {
    let project = ProjectContext::discover(args.project_dir.as_deref(), args.package.as_deref())?;
    inspect_project(&project, &args.to_options()).await
}

fn discover_optional_project(db: &DbArgs) -> Option<ProjectContext> {
    ProjectContext::discover(db.project_dir.as_deref(), db.package.as_deref()).ok()
}

fn resolve_database_url(
    explicit: Option<&str>,
    project: Option<&ProjectContext>,
) -> Result<String> {
    if let Some(url) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(url.to_owned());
    }
    if let Some(url) = project.and_then(|p| p.database_url.as_deref()) {
        return Ok(url.to_owned());
    }
    if let Ok(url) = std::env::var("DATABASE_URL")
        && !url.trim().is_empty()
    {
        return Ok(url);
    }
    bail!("DATABASE_URL is not set; pass `--database-url <URL>` or set `DATABASE_URL` in `.env`")
}

fn resolve_migrations_dir(explicit: Option<&Path>, project: Option<&ProjectContext>) -> PathBuf {
    explicit.map_or_else(
        || project.map_or_else(|| PathBuf::from("migrations"), |p| p.migrations_dir.clone()),
        Path::to_path_buf,
    )
}

fn run_generate_migration(
    name: &str,
    dir: Option<&Path>,
    project_dir: Option<&Path>,
    package: Option<&str>,
) -> Result<String> {
    let project = ProjectContext::discover(project_dir, package).ok();
    let migrations_dir = resolve_migrations_dir(dir, project.as_ref());
    let path = generate_migration(&migrations_dir, name, None, None)?;
    Ok(format!("Generated migration at `{}`.", path.display()))
}

fn parse_optional_fields(raw: Option<&str>) -> Result<Vec<FieldSpec>> {
    match raw {
        Some(csv) if !csv.trim().is_empty() => FieldSpec::parse_csv(csv),
        _ => Ok(Vec::new()),
    }
}

fn format_make_resource_summary(
    pascal: &str,
    snake: &str,
    orm: bool,
    written: &[PathBuf],
    wire: Option<&crate::wiring::WireReport>,
) -> String {
    let files_list = written
        .iter()
        .map(|p| format!("  - {}", p.display()))
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = format!(
        "Generated `{pascal}` resource ({} files):\n{files_list}",
        written.len()
    );
    if let Some(report) = wire
        && !report.changes.is_empty()
    {
        let _ = write!(out, "\n\nUpdated `{}`:", report.file.display());
        for change in &report.changes {
            let _ = write!(out, "\n  - {change}");
        }
        return out;
    }
    let state_hint = if orm {
        "  // Ensure `.state(db)` (DatabaseConnection) is registered on App".to_owned()
    } else {
        format!("  .state({snake}::store::{pascal}Store::default())")
    };
    let _ = write!(
        out,
        "\n\nWire it in `src/lib.rs`:\n  pub mod {snake};\n{state_hint}\n  .resource::<{snake}::{pascal}>()"
    );
    out
}

fn format_migration_run_report(verb: &str, report: &MigrationRunReport) -> String {
    if report.executed.is_empty() {
        return "No migrations to run.".to_owned();
    }
    let mut out = if report.dry_run {
        format!(
            "Dry run — would process {} migration(s):",
            report.executed.len()
        )
    } else {
        format!("{verb} {} migration(s):", report.executed.len())
    };
    for name in &report.executed {
        let _ = write!(out, "\n  - {name}");
    }
    if report.dry_run && !report.preview_sql.is_empty() {
        for (version, sql) in &report.preview_sql {
            let _ = write!(out, "\n\n-- {version}\n{sql}");
        }
    }
    out
}

async fn load_openapi_json(input: &str) -> Result<Value> {
    if input.starts_with("http://") || input.starts_with("https://") {
        let resp = reqwest::get(input)
            .await
            .with_context(|| format!("fetch OpenAPI document from `{input}`"))?
            .error_for_status()
            .with_context(|| format!("HTTP error fetching `{input}`"))?;
        resp.json::<Value>()
            .await
            .with_context(|| format!("parse OpenAPI JSON from `{input}`"))
    } else {
        let raw =
            fs::read_to_string(input).with_context(|| format!("read OpenAPI file `{input}`"))?;
        serde_json::from_str(&raw).with_context(|| format!("parse OpenAPI JSON file `{input}`"))
    }
}

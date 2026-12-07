//! Command-line argument parsing and dispatch for the `veyrheim` binary.

use std::fmt::Write as _;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::engine::ArgValueCompleter;
use serde_json::Value;

use crate::completions::{
    CompletionShell, complete_auth_kinds, complete_db_kinds, complete_docs_uis, complete_dto_kinds,
    complete_entity_names, complete_http_methods, complete_output_formats,
    complete_processor_kinds, complete_provider_kinds, complete_resource_names,
    complete_route_paths, complete_shells, generate_completions, generate_dynamic_registration,
    install_completions,
};
use crate::console::{Console, Spinner};
use crate::db::migrations::{
    MigrationRunReport, generate_migration, migrate_down, migrate_fresh, migrate_up,
    migration_status, render_migration_status_styled,
};
use crate::db::schema_diff::{generate_diff_migration_styled, validate_schema_styled};
use crate::db::{
    DbBackendKind, create_database, drop_database, redact_database_url, run_query_styled,
    run_seeds, test_connection,
};
use crate::inspect::{InspectOptions, InspectResult, inspect_project};
use crate::inspect_cmds::{
    CachePurgeOptions, RouteListFilter, build_doctor_checks, export_hydra, export_openapi,
    match_route, render_about_styled, render_debug_resource_styled, render_debug_security_styled,
    render_debug_state_styled, render_doctor_report_styled, render_route_list_styled,
    render_route_match_styled, run_cache_purge, run_list_styled,
};
use crate::lifecycle::{
    BuildOptions, ServeOptions, StartOptions, run_build_styled, run_serve_styled, run_start,
};
use crate::makers::authenticator::{generate_authenticator_files, resolve_authenticator_wizard};
use crate::makers::dto::{generate_dto_files, resolve_dto_interactive};
use crate::makers::entity::{EntityResolution, plan_new_entity, resolve_entity_wizard};
use crate::makers::filter::{generate_filter_files, resolve_filter_interactive};
use crate::makers::hook::{generate_hook_files, resolve_hook_interactive};
use crate::makers::mapper::{generate_mapper_files, resolve_mapper_interactive};
use crate::makers::plan::{FollowUpAction, prompt_follow_up};
use crate::makers::processor::{generate_processor_files, resolve_processor_wizard};
use crate::makers::provider::{generate_provider_files, resolve_provider_wizard};
use crate::makers::seeder::{generate_seeder_files, resolve_seeder_interactive};
use crate::makers::test_gen::{generate_test_files, resolve_test_interactive};
use crate::makers::updater::{plan_entity_changes, plan_resource_update};
use crate::makers::voter::{generate_voter_files, resolve_voter_interactive};
use crate::makers::{plan_from_generated, resolve_migration_name_interactive};
use crate::naming::{to_kebab_case, to_pascal_case, to_snake_case};
use crate::output::OutputFormat;
use crate::project::ProjectContext;
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TerminalPrompter};
use crate::scaffold_project::{DbKind, create_project_for_spec, resolve_new_project_interactive};
use crate::scaffold_resource::{
    ResourceCompanions, ResourceResolution, plan_new_resource_with_companions,
    resolve_resource_wizard,
};
use crate::theme::{ColorMode, Theme};
use crate::ts_codegen::{TsCodegenOptions, generate_typescript_from_openapi};
use crate::wiring::WireItem;

/// Command-line scaffolding, inspection, database, and code-generation tool for **Veyrheim**.
#[derive(Debug, Parser)]
#[command(name = "veyrheim", version, about, long_about = None, styles = crate::theme::clap_styles())]
pub struct Cli {
    /// Disable interactive prompts and use defaults or fail when required values are missing.
    #[arg(short = 'n', long, global = true)]
    pub no_interaction: bool,

    /// Control ANSI color output (`auto`, `always`, or `never`).
    #[arg(long, value_enum, default_value_t = ColorMode::Auto, global = true)]
    pub color: ColorMode,

    /// Disable ANSI color output (equivalent to `--color never`).
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Automatically accept file write previews without disabling interactive prompts.
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,

    /// Subcommand to execute (prints the categorized command list when omitted).
    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    /// Builds the root [`clap::Command`] with categorized `--help` output styled for `color_mode`.
    #[must_use]
    pub fn command_with_help(color_mode: ColorMode) -> clap::Command {
        let clap_color = match color_mode {
            ColorMode::Auto => clap::ColorChoice::Auto,
            ColorMode::Always => clap::ColorChoice::Always,
            ColorMode::Never => clap::ColorChoice::Never,
        };
        let theme = Theme::detect(color_mode);
        let categories = crate::inspect_cmds::render_command_categories_styled(theme)
            .trim_end()
            .to_owned();
        let template = format!(
            "{{about-with-newline}}\n{{usage-heading}} {{usage}}{{after-help}}\n\n{}\n{{options}}",
            theme.heading("Options:")
        );
        Self::command()
            .color(clap_color)
            .after_help(categories)
            .help_template(template)
    }

    /// Parses CLI arguments using the categorized root `--help` template, exiting on error or help.
    #[must_use]
    pub fn parse_from_styled<I, T>(args: I, color_mode: ColorMode) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        match Self::try_parse_from_styled(args, color_mode) {
            Ok(cli) => cli,
            Err(err) => err.exit(),
        }
    }

    /// Attempts to parse CLI arguments using the categorized root `--help` template.
    ///
    /// # Errors
    ///
    /// Returns a [`clap::Error`] when argument parsing fails or when `--help` / `--version` is
    /// requested.
    pub fn try_parse_from_styled<I, T>(args: I, color_mode: ColorMode) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let matches = Self::command_with_help(color_mode).try_get_matches_from(args)?;
        <Self as clap::FromArgMatches>::from_arg_matches(&matches)
    }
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
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Run diagnostic checks on Rust toolchain, project, app introspection, and database.
    #[command(visible_alias = "check")]
    Doctor {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
        format: String,
        /// Explicit database connection URL to verify.
        #[arg(long)]
        database_url: Option<String>,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Generate or install dynamic and static shell completion scripts.
    #[command(visible_alias = "completion")]
    Completions {
        /// Target shell (`bash`, `zsh`, `fish`, `elvish`, or `powershell`).
        #[arg(add = ArgValueCompleter::new(complete_shells))]
        shell: Option<String>,
        /// Emit an offline static completion script instead of dynamic registration.
        #[arg(long)]
        r#static: bool,
        /// Idempotently install the dynamic completion snippet into your shell RC file.
        #[arg(long)]
        install: bool,
    },
}

/// Arguments for `veyrheim serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Interface address override (overrides `BIND_ADDR`; defaults to `127.0.0.1`).
    #[arg(long)]
    pub host: Option<String>,
    /// TCP port override (overrides `BIND_ADDR`; defaults to `3000`).
    #[arg(long)]
    pub port: Option<u16>,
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
        /// Starter resource name (defaults to `Item`; ignored when `--minimal` is passed).
        #[arg(long)]
        resource: Option<String>,
        /// Scaffold a minimal empty project without starter resources or example services.
        #[arg(long)]
        minimal: bool,
        /// Database backend (`sqlite`, `postgres`, or `mysql`).
        #[arg(long, add = ArgValueCompleter::new(complete_db_kinds))]
        db: Option<String>,
        /// Default HTTP listening port in `config/veyrheim.toml`.
        #[arg(long)]
        port: Option<u16>,
        /// Comma-separated OpenAPI documentation UIs (`swagger`, `scalar`, `redoc`, `all`, or `none`).
        #[arg(long, add = ArgValueCompleter::new(complete_docs_uis))]
        docs: Option<String>,
        /// Optional local path to a `veyrheim/crates` checkout (for workspace/unreleased testing).
        #[arg(long)]
        veyrheim_path: Option<PathBuf>,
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
    #[arg(long, add = ArgValueCompleter::new(complete_http_methods))]
    pub method: Option<String>,
    /// Filter by owning resource short name.
    #[arg(long, add = ArgValueCompleter::new(complete_resource_names))]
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
    #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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
        #[arg(add = ArgValueCompleter::new(complete_http_methods))]
        method: String,
        /// Request path (e.g. `/api/books/123`).
        #[arg(add = ArgValueCompleter::new(complete_route_paths))]
        path: String,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Inspect registered API resources, properties, operations, and filters.
    #[command(name = "debug:resource", visible_alias = "debug-resource")]
    DebugResource {
        /// Optional resource short name to inspect in detail.
        #[arg(add = ArgValueCompleter::new(complete_resource_names))]
        name: Option<String>,
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
        format: String,
        /// Application introspection options.
        #[command(flatten)]
        inspect: InspectArgs,
    },

    /// Inspect authenticator, voters, and resource/operation security expressions.
    #[command(name = "debug:security", visible_alias = "debug-security")]
    DebugSecurity {
        /// Output format (`table` or `json`).
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args)]
pub struct MakeResourceArgs {
    /// Resource struct name in `PascalCase` (e.g. `Article`).
    #[arg(add = ArgValueCompleter::new(complete_resource_names))]
    pub name: Option<String>,
    /// Explicit collection base path (defaults to `/<plural-kebab-name>`).
    #[arg(long)]
    pub path: Option<String>,
    /// Parent source directory where `<snake_name>/` will be created.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Comma-separated operations (`get,get_collection,post,put,patch,delete`).
    #[arg(long)]
    pub operations: Option<String>,
    /// Comma-separated field definitions (`title:String,pages:i32,summary:Option<String>`).
    #[arg(long)]
    pub fields: Option<String>,
    /// Optional resource-level security expression (e.g. `is_granted('ROLE_USER')`).
    #[arg(long)]
    pub security: Option<String>,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
    /// Skip automatic `src/lib.rs` wiring.
    #[arg(long)]
    pub no_wire: bool,
    /// Skip generating a SQL migration alongside the new resource.
    #[arg(long)]
    pub no_migration: bool,
    /// Skip generating a SQL seeder alongside the new resource.
    #[arg(long)]
    pub no_seeder: bool,
    /// Skip generating an HTTP integration test alongside the new resource.
    #[arg(long)]
    pub no_test: bool,
}

/// Arguments for `veyrheim make:entity`.
#[derive(Debug, Args)]
pub struct MakeEntityArgs {
    /// Entity name in `PascalCase` (e.g. `Article`).
    #[arg(add = ArgValueCompleter::new(complete_entity_names))]
    pub name: Option<String>,
    /// Explicit SQL table name (defaults to plural `snake_case`).
    #[arg(long)]
    pub table: Option<String>,
    /// Parent source directory.
    #[arg(long, default_value = "src")]
    pub dir: PathBuf,
    /// Comma-separated column definitions (`title:String,pages:i32`).
    #[arg(long)]
    pub fields: Option<String>,
    /// Target entities for `belongs_to` relations (repeatable).
    #[arg(long = "belongs-to", add = ArgValueCompleter::new(complete_entity_names))]
    pub belongs_to: Vec<String>,
    /// Database backend override (`sqlite`, `postgres`, or `mysql`); inferred from project when omitted.
    #[arg(long, add = ArgValueCompleter::new(complete_db_kinds))]
    pub db: Option<String>,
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
    #[arg(long, add = ArgValueCompleter::new(complete_resource_names))]
    pub resource: Option<String>,
    /// Provider kind (`item`, `collection`, or `subresource`).
    #[arg(long, add = ArgValueCompleter::new(complete_provider_kinds))]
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
    #[arg(long, add = ArgValueCompleter::new(complete_resource_names))]
    pub resource: Option<String>,
    /// Processor kind (`create`, `update`, `delete`, `custom`, or `messenger`).
    #[arg(long, add = ArgValueCompleter::new(complete_processor_kinds))]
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
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:seeder`.
#[derive(Debug, Args)]
pub struct MakeSeederArgs {
    /// Seeder name (e.g. `Books`).
    #[arg(add = ArgValueCompleter::new(complete_entity_names))]
    pub name: Option<String>,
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
    #[arg(add = ArgValueCompleter::new(complete_resource_names))]
    pub name: Option<String>,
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
    pub name: Option<String>,
    /// Optional target resource short name.
    #[arg(long, add = ArgValueCompleter::new(complete_resource_names))]
    pub resource: Option<String>,
    /// DTO kind (`input`, `output`, or `both`).
    #[arg(long, add = ArgValueCompleter::new(complete_dto_kinds))]
    pub kind: Option<String>,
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
    pub name: Option<String>,
    /// Optional target resource short name.
    #[arg(long, add = ArgValueCompleter::new(complete_resource_names))]
    pub resource: Option<String>,
    /// Security attribute checked by `supports`.
    #[arg(long)]
    pub attribute: Option<String>,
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
    #[arg(long, add = ArgValueCompleter::new(complete_auth_kinds))]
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
    pub name: Option<String>,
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
    pub name: Option<String>,
    /// Query parameter name advertised in OpenAPI and `hydra:search`.
    #[arg(long)]
    pub param: Option<String>,
    /// Parsed Rust value type.
    #[arg(long)]
    pub value_type: Option<String>,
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
    #[arg(add = ArgValueCompleter::new(complete_resource_names))]
    pub resource: Option<String>,
    /// Optional explicit base route path.
    #[arg(long)]
    pub path: Option<String>,
    /// Output directory for integration tests.
    #[arg(long, default_value = "tests")]
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `veyrheim make:migration`.
#[derive(Debug, Args)]
pub struct MakeMigrationArgs {
    /// Migration name (e.g. `create_books`).
    pub name: Option<String>,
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

    /// Generate a `veyrheim::test::TestClient` integration test skeleton.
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
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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
        name: Option<String>,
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
        #[arg(long, default_value = "table", add = ArgValueCompleter::new(complete_output_formats))]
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

#[derive(Debug, Clone, Copy)]
struct ExecContext {
    no_interaction: bool,
    theme: Theme,
    stderr_theme: Theme,
    interactive: bool,
    yes: bool,
}

impl ExecContext {
    fn from_cli(cli: &Cli) -> Self {
        let color_mode = if cli.no_color {
            ColorMode::Never
        } else {
            cli.color
        };
        let theme = Theme::detect(color_mode);
        let stderr_theme = Theme::detect_stderr(color_mode);
        let interactive = !cli.no_interaction
            && std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal();
        Self {
            no_interaction: cli.no_interaction,
            theme,
            stderr_theme,
            interactive,
            yes: cli.yes,
        }
    }

    fn console(self) -> Console {
        Console::new(self.theme, self.interactive)
    }

    fn prompter(self) -> TerminalPrompter {
        TerminalPrompter::detect_with_theme(self.no_interaction, self.stderr_theme)
    }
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
    let ctx = ExecContext::from_cli(&cli);
    let Some(command) = cli.command else {
        return Ok(run_list_styled(ctx.theme));
    };
    match command {
        Command::General(cmd) => Box::pin(dispatch_general(*cmd, ctx)).await,
        Command::Lifecycle(cmd) => Box::pin(dispatch_lifecycle(*cmd, ctx)).await,
        Command::Inspect(cmd) => Box::pin(dispatch_inspect(*cmd, ctx)).await,
        Command::Make(cmd) => Box::pin(dispatch_make(*cmd, ctx)).await,
        Command::Database(cmd) => Box::pin(dispatch_db(*cmd, ctx)).await,
        Command::Migrations(cmd) => Box::pin(dispatch_migrations(*cmd, ctx)).await,
        Command::Codegen(cmd) => Box::pin(dispatch_codegen(*cmd, ctx)).await,
    }
}

async fn dispatch_general(cmd: GeneralCommand, ctx: ExecContext) -> Result<String> {
    match cmd {
        GeneralCommand::List => Ok(run_list_styled(ctx.theme)),
        GeneralCommand::About { format, inspect } => {
            Box::pin(run_about(&format, &inspect, ctx)).await
        }
        GeneralCommand::Doctor {
            format,
            database_url,
            inspect,
        } => Box::pin(run_doctor(&format, database_url.as_deref(), &inspect, ctx)).await,
        GeneralCommand::Completions {
            shell,
            r#static,
            install,
        } => run_completions(shell.as_deref(), r#static, install, ctx),
    }
}

fn run_completions(
    shell: Option<&str>,
    static_mode: bool,
    install: bool,
    ctx: ExecContext,
) -> Result<String> {
    let parsed = if let Some(raw) = shell {
        CompletionShell::parse(raw)?
    } else if ctx.interactive {
        let mut prompter = ctx.prompter();
        let items = [
            SelectItem::new("zsh", "Z shell (~/.zshrc)"),
            SelectItem::new("bash", "Bourne-again shell (~/.bashrc)"),
            SelectItem::new(
                "fish",
                "Friendly interactive shell (~/.config/fish/config.fish)",
            ),
            SelectItem::new("elvish", "Elvish shell (~/.config/elvish/rc.elv)"),
            SelectItem::new("powershell", "PowerShell profile"),
        ];
        let picked = prompter.select_items("Select target shell", &items, 0)?;
        CompletionShell::parse(&items[picked].value)?
    } else {
        bail!(
            "missing required `<SHELL>` argument in non-interactive mode (expected one of: bash, zsh, fish, elvish, powershell)"
        );
    };

    if install {
        let home_dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "could not determine home directory (`HOME` / `USERPROFILE` is not set)"
                )
            })?;
        let report = install_completions(parsed, "veyrheim", &home_dir)?;
        let console = ctx.console();
        let mut out = if report.already_installed {
            console.render_note(&format!(
                "Dynamic completions are already installed in `{}`.",
                report.target_file.display()
            ))
        } else {
            console.render_success(&format!(
                "Installed dynamic completions in `{}`.",
                report.target_file.display()
            ))
        };
        out.push_str(&console.render_tip(&format!(
            "Reload your shell or run `{}` to activate completions immediately.",
            report.snippet
        )));
        return Ok(out);
    }

    if static_mode {
        let mut cmd = Cli::command();
        Ok(generate_completions(parsed, &mut cmd, "veyrheim"))
    } else {
        generate_dynamic_registration(parsed, "veyrheim")
    }
}

async fn dispatch_codegen(cmd: CodegenCommand, ctx: ExecContext) -> Result<String> {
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
                ctx,
            ))
            .await
        }
    }
}

async fn run_about(format: &str, inspect: &InspectArgs, ctx: ExecContext) -> Result<String> {
    let fmt = OutputFormat::parse(format)?;
    let project =
        ProjectContext::discover(inspect.project_dir.as_deref(), inspect.package.as_deref()).ok();
    let inspected = match project.as_ref() {
        Some(proj) => {
            let spinner = Spinner::start(
                "Introspecting Veyrheim application...",
                !ctx.no_interaction && !inspect.static_only && fmt != OutputFormat::Json,
            );
            let res = inspect_project(proj, &inspect.to_options()).await.ok();
            spinner.finish_and_clear();
            res
        }
        None => None,
    };
    let warnings = inspected
        .as_ref()
        .map_or(&[][..], |r| r.warnings.as_slice());
    let db_redacted = project
        .as_ref()
        .and_then(|p| p.database_url.as_deref())
        .map(redact_database_url);
    render_about_styled(
        project.as_ref(),
        inspected.as_ref().map(|r| &r.manifest),
        warnings,
        db_redacted.as_deref(),
        fmt,
        ctx.theme,
    )
}

async fn run_doctor(
    format: &str,
    database_url: Option<&str>,
    inspect: &InspectArgs,
    ctx: ExecContext,
) -> Result<String> {
    let fmt = OutputFormat::parse(format)?;
    let project =
        ProjectContext::discover(inspect.project_dir.as_deref(), inspect.package.as_deref()).ok();
    let inspect_outcome: Option<Result<InspectResult, String>> = match project.as_ref() {
        Some(proj) => {
            let spinner = Spinner::start(
                "Running application diagnostics...",
                !ctx.no_interaction && !inspect.static_only && fmt != OutputFormat::Json,
            );
            let res = inspect_project(proj, &inspect.to_options())
                .await
                .map_err(|e| format!("{e:#}"));
            spinner.finish_and_clear();
            Some(res)
        }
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
    let (report, all_ok) = render_doctor_report_styled(&checks, fmt, ctx.theme)?;
    if all_ok {
        Ok(report)
    } else {
        bail!("{report}")
    }
}

#[allow(clippy::too_many_lines)]
async fn dispatch_lifecycle(cmd: LifecycleCommand, ctx: ExecContext) -> Result<String> {
    match cmd {
        LifecycleCommand::New {
            name,
            dir,
            resource,
            minimal,
            db,
            port,
            docs,
            veyrheim_path,
            force,
        } => {
            let mut prompter = ctx.prompter();
            let mut spec = resolve_new_project_interactive(
                &mut prompter,
                name,
                dir,
                resource,
                minimal,
                db,
                port,
                docs,
                force,
            )?;
            spec.veyrheim_path = veyrheim_path;
            let written = create_project_for_spec(&spec)?;
            let console = ctx.console();
            let mut out = console.render_success(&format!(
                "Created Veyrheim project `{}` in `{}` ({} files).",
                to_kebab_case(&spec.name),
                spec.destination.display(),
                written.len(),
            ));
            out.push('\n');
            out.push_str(&console.render_section("Next steps"));
            let _ = writeln!(
                out,
                "  {} cd {}",
                ctx.theme.accent("▸"),
                ctx.theme.path(&spec.destination.display().to_string())
            );
            if matches!(spec.db, DbKind::Postgres | DbKind::Mysql) {
                let _ = writeln!(
                    out,
                    "  {} {}",
                    ctx.theme.accent("▸"),
                    ctx.theme.command("docker compose up -d --wait")
                );
            }
            let _ = writeln!(
                out,
                "  {} {}",
                ctx.theme.accent("▸"),
                ctx.theme.command("cargo test")
            );
            let _ = writeln!(
                out,
                "  {} {}",
                ctx.theme.accent("▸"),
                ctx.theme.command("veyrheim serve --open")
            );
            out.push('\n');
            out.push_str(&console.render_section("What's included"));
            let _ = writeln!(
                out,
                "  {} {} — prefix, docs UIs, health check, OpenAPI metadata, and caching",
                ctx.theme.accent("▸"),
                ctx.theme.path("config/")
            );
            if !spec.minimal {
                let res_name = spec.resource.as_deref().unwrap_or("Item");
                let _ = writeln!(
                    out,
                    "  {} {} starter resource (`#[api_resource]`, `#[api_dto]`, ORM CRUD, validation, caching)",
                    ctx.theme.accent("▸"),
                    ctx.theme.path(&format!("src/{}/", to_snake_case(res_name)))
                );
                let _ = writeln!(
                    out,
                    "  {} auto-discovered services (`src/audit_hook.rs`, `src/authenticator.rs`, `src/access_voter.rs`, `src/status.rs`)",
                    ctx.theme.accent("▸")
                );
            }
            out.push('\n');
            out.push_str(&console.render_section("Build your API"));
            for (cmd, desc) in [
                (
                    "veyrheim make:resource",
                    "scaffold a new API resource slice",
                ),
                (
                    "veyrheim make:authenticator",
                    "add JWT, API key, or bearer authentication",
                ),
                (
                    "veyrheim make:voter",
                    "add fine-grained authorization rules",
                ),
                ("veyrheim make:hook", "add request lifecycle hooks"),
                (
                    "veyrheim list",
                    "browse all CLI generators and database commands",
                ),
            ] {
                let _ = writeln!(
                    out,
                    "  {} {} {}",
                    ctx.theme.accent("▸"),
                    ctx.theme.command(cmd),
                    ctx.theme.muted(&format!("— {desc}"))
                );
            }
            Ok(out)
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
            Box::pin(run_serve_styled(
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
                ctx.stderr_theme,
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
            Box::pin(run_build_styled(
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
                ctx.stderr_theme,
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
                let spinner = Spinner::start("Applying pending migrations...", !ctx.no_interaction);
                let res = Box::pin(migrate_up(&url, &project.migrations_dir, None, false)).await;
                spinner.finish_and_clear();
                let _ = res?;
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

#[allow(clippy::too_many_lines)]
async fn dispatch_inspect(cmd: InspectCommand, ctx: ExecContext) -> Result<String> {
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
            let inspected =
                introspect(&inspect, !ctx.no_interaction && fmt != OutputFormat::Json).await?;
            render_route_list_styled(
                &inspected.manifest,
                &RouteListFilter {
                    method,
                    resource,
                    path,
                    kind,
                    include_framework: !api_only,
                },
                fmt,
                ctx.theme,
            )
        }
        InspectCommand::RouteMatch {
            method,
            path,
            format,
            inspect,
        } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected =
                introspect(&inspect, !ctx.no_interaction && fmt != OutputFormat::Json).await?;
            let matched = match_route(&inspected.manifest, &method, &path);
            render_route_match_styled(&matched, fmt, ctx.theme)
        }
        InspectCommand::DebugResource {
            name,
            format,
            inspect,
        } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected =
                introspect(&inspect, !ctx.no_interaction && fmt != OutputFormat::Json).await?;
            render_debug_resource_styled(&inspected.manifest, name.as_deref(), fmt, ctx.theme)
        }
        InspectCommand::DebugSecurity { format, inspect } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected =
                introspect(&inspect, !ctx.no_interaction && fmt != OutputFormat::Json).await?;
            render_debug_security_styled(&inspected.manifest, fmt, ctx.theme)
        }
        InspectCommand::DebugState { format, inspect } => {
            let fmt = OutputFormat::parse(&format)?;
            let inspected =
                introspect(&inspect, !ctx.no_interaction && fmt != OutputFormat::Json).await?;
            render_debug_state_styled(&inspected.manifest, fmt, ctx.theme)
        }
        InspectCommand::OpenApiExport {
            output,
            compact,
            inspect,
        } => {
            let inspected = introspect(&inspect, !ctx.no_interaction && output != "-").await?;
            export_openapi(&inspected.manifest, &output, !compact)
        }
        InspectCommand::HydraExport {
            output,
            compact,
            inspect,
        } => {
            let inspected = introspect(&inspect, !ctx.no_interaction && output != "-").await?;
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

fn discover_index_for_dir(src_dir: &Path) -> (Option<ProjectContext>, ProjectIndex) {
    let project = ProjectContext::discover(Some(src_dir), None)
        .ok()
        .or_else(|| {
            src_dir
                .parent()
                .and_then(|p| ProjectContext::discover(Some(p), None).ok())
        });
    let mut index = ProjectIndex::scan_dir(src_dir);
    if let Some(proj) = &project {
        if index.package_name.is_none() {
            index.package_name.clone_from(&proj.package_name);
        }
        index.has_orm = index.has_orm || proj.has_orm;
        if index.db_backend.is_none() {
            index.db_backend = proj.db_backend;
        }
        if index.project_root.is_none() {
            index.project_root = Some(proj.root.clone());
        }
    }
    (project, index)
}

#[allow(clippy::too_many_lines)]
async fn dispatch_make(cmd: MakeCommand, ctx: ExecContext) -> Result<String> {
    let mut prompter = ctx.prompter();
    let console = ctx.console();
    match cmd {
        MakeCommand::MakeResource(args) => {
            let MakeResourceArgs {
                name,
                path,
                dir,
                operations,
                fields,
                security,
                force,
                no_wire,
                no_migration,
                no_seeder,
                no_test,
            } = *args;
            let (project, index) = discover_index_for_dir(&dir);
            let requested_companions = ResourceCompanions {
                migration: !no_migration,
                seeder: !no_seeder,
                test: !no_test,
            };
            let resolution = resolve_resource_wizard(
                &mut prompter,
                &index,
                ctx.theme,
                name,
                path,
                dir,
                operations,
                fields,
                security,
                requested_companions,
                force,
            )?;

            let (pascal, plan, target_dir, allow_overwrite, is_update) = match resolution {
                ResourceResolution::Create {
                    opts,
                    security,
                    companions,
                } => {
                    let pascal = to_pascal_case(&opts.name);
                    let project_root = if let Some(p) = project.as_ref()
                        && (opts.dir.is_relative() || opts.dir.starts_with(&p.root))
                    {
                        p.root.clone()
                    } else {
                        opts.dir
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
                    };
                    let crate_name = project
                        .as_ref()
                        .and_then(|p| p.package_name.as_deref())
                        .unwrap_or("my_api");
                    let db_backend = index.db_backend.unwrap_or(DbBackendKind::Sqlite);
                    let plan = plan_new_resource_with_companions(
                        &opts,
                        security.as_deref(),
                        no_wire,
                        companions,
                        &project_root,
                        crate_name,
                        db_backend,
                    )?;
                    (pascal, plan, opts.dir, opts.force, false)
                }
                ResourceResolution::Update {
                    name,
                    dir,
                    new_fields,
                } => {
                    let pascal = to_pascal_case(&name);
                    let plan = plan_resource_update(&dir, &name, &new_fields)?;
                    if plan.is_empty() {
                        return Ok(console
                            .render_note("No new fields to add; files are already up to date."));
                    }
                    (pascal, plan, dir, false, true)
                }
            };
            let outcome =
                plan.confirm_and_apply(&mut prompter, &console, allow_overwrite, ctx.yes)?;
            let mut out = outcome.summary;
            if outcome.applied && is_update && ctx.interactive {
                let follow_up = run_resource_follow_up(
                    &mut prompter,
                    &console,
                    &pascal,
                    &target_dir,
                    project.as_ref(),
                    ctx,
                )
                .await?;
                if !follow_up.is_empty() {
                    out.push('\n');
                    out.push_str(&follow_up);
                }
            }
            Ok(out)
        }
        MakeCommand::MakeEntity(args) => {
            let MakeEntityArgs {
                name,
                table,
                dir,
                fields,
                belongs_to,
                db,
                force,
            } = *args;
            let (project, index) = discover_index_for_dir(&dir);
            let db_backend = match db.as_deref() {
                Some(raw) => DbKind::parse(raw)?.into(),
                None => index.db_backend.unwrap_or(DbBackendKind::Sqlite),
            };
            let resolution = resolve_entity_wizard(
                &mut prompter,
                &index,
                db_backend,
                ctx.theme,
                name,
                table,
                dir,
                fields,
                &belongs_to,
                force,
            )?;

            let (pascal, plan, target_dir, allow_overwrite) = match resolution {
                EntityResolution::Create(opts) => {
                    let pascal = to_pascal_case(&opts.name);
                    let plan = plan_new_entity(&opts)?;
                    (pascal, plan, opts.dir, opts.force)
                }
                EntityResolution::Update {
                    name,
                    dir,
                    db_backend,
                    new_columns,
                    new_relations,
                } => {
                    let pascal = to_pascal_case(&name);
                    let plan =
                        plan_entity_changes(&dir, &name, db_backend, &new_columns, &new_relations)?;
                    if plan.is_empty() {
                        return Ok(console
                            .render_note("No new fields to add; files are already up to date."));
                    }
                    (pascal, plan, dir, false)
                }
            };
            let outcome =
                plan.confirm_and_apply(&mut prompter, &console, allow_overwrite, ctx.yes)?;
            let mut out = outcome.summary;
            if outcome.applied && ctx.interactive {
                let follow_up = run_entity_follow_up(
                    &mut prompter,
                    &console,
                    &pascal,
                    &target_dir,
                    project.as_ref(),
                    ctx,
                )
                .await?;
                if !follow_up.is_empty() {
                    out.push('\n');
                    out.push_str(&follow_up);
                }
            }
            Ok(out)
        }
        MakeCommand::MakeMapper(args) => {
            let MakeMapperArgs {
                name,
                dir,
                fields,
                force,
            } = *args;
            let (_, index) = discover_index_for_dir(&dir);
            let opts = resolve_mapper_interactive(
                &mut prompter,
                &index,
                ctx.theme,
                name,
                dir,
                fields,
                force,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let files = generate_mapper_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create mapper for `{pascal}`"),
                &opts.dir,
                &files,
                None,
                &[format!(
                    "Wire `mapper::{pascal}Mapper` in your ORM providers and processors."
                )],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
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
                force,
            } = *args;
            let (_, index) = discover_index_for_dir(&dir);
            let opts = resolve_provider_wizard(
                &mut prompter,
                &index,
                resource,
                kind,
                name,
                uri_var,
                dir,
                state,
                None,
                force,
            )?;
            let files = generate_provider_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create provider for `{}`", to_pascal_case(&opts.resource)),
                &opts.dir,
                &files,
                None,
                &["Reference the provider in `#[api(operations(...))]`.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
                .summary)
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
                force,
            } = *args;
            let (_, index) = discover_index_for_dir(&dir);
            let opts = resolve_processor_wizard(
                &mut prompter,
                &index,
                resource,
                kind,
                name,
                input,
                output,
                dir,
                state,
                None,
                force,
            )?;
            let files = generate_processor_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create processor for `{}`", to_pascal_case(&opts.resource)),
                &opts.dir,
                &files,
                None,
                &["Reference the processor in `#[api(operations(...))]`.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
                .summary)
        }
        MakeCommand::MakeDto(args) => {
            let MakeDtoArgs {
                name,
                resource,
                kind,
                fields,
                dir,
                force,
            } = *args;
            let (_, index) = discover_index_for_dir(&dir);
            let opts = resolve_dto_interactive(
                &mut prompter,
                &index,
                ctx.theme,
                name,
                resource,
                kind,
                fields,
                dir,
                force,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let files = generate_dto_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create DTO `{pascal}`"),
                &opts.dir,
                &files,
                None,
                &["Bind the DTO via `input = ...` or `output = ...` on an operation.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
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
            let (_, index) = discover_index_for_dir(&dir);
            let opts = resolve_voter_interactive(
                &mut prompter,
                &index,
                name,
                resource,
                attribute,
                dir,
                no_wire,
                force,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let snake = to_snake_case(&pascal);
            let files = generate_voter_files(&opts)?;
            let wire_item = WireItem::Voter {
                mod_name: snake,
                struct_name: pascal.clone(),
            };
            let plan = plan_from_generated(
                format!("Create voter `{pascal}`"),
                &opts.dir,
                &files,
                Some((&opts.dir, &wire_item, opts.no_wire)),
                &[format!(
                    "Reference `is_granted('{}')` in `#[api(security = \"...\")]`.",
                    opts.attribute
                )],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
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
                resolve_authenticator_wizard(&mut prompter, name, kind, dir, no_wire, force)?;
            let pascal = to_pascal_case(&opts.name);
            let snake = to_snake_case(&pascal);
            let files = generate_authenticator_files(&opts)?;
            let wire_item = WireItem::Authenticator {
                mod_name: snake,
                struct_name: pascal.clone(),
            };
            let plan = plan_from_generated(
                format!("Create authenticator `{pascal}`"),
                &opts.dir,
                &files,
                Some((&opts.dir, &wire_item, opts.no_wire)),
                &[
                    "Replace the placeholder token validation with your production verifier."
                        .to_owned(),
                ],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
                .summary)
        }
        MakeCommand::MakeHook(args) => {
            let MakeHookArgs {
                name,
                dir,
                force,
                no_wire,
            } = *args;
            let opts = resolve_hook_interactive(&mut prompter, name, dir, no_wire, force)?;
            let pascal = to_pascal_case(&opts.name);
            let snake = to_snake_case(&pascal);
            let files = generate_hook_files(&opts)?;
            let wire_item = WireItem::Hook {
                mod_name: snake,
                struct_name: pascal.clone(),
            };
            let plan = plan_from_generated(
                format!("Create lifecycle hook `{pascal}`"),
                &opts.dir,
                &files,
                Some((&opts.dir, &wire_item, opts.no_wire)),
                &[
                    "Return `Err(ApiError::...)` from `on_event` to abort a request at any stage."
                        .to_owned(),
                ],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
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
            let opts =
                resolve_filter_interactive(&mut prompter, name, param, value_type, dir, force)?;
            let pascal = to_pascal_case(&opts.name);
            let files = generate_filter_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create custom filter `{pascal}`"),
                &opts.dir,
                &files,
                None,
                &["Register the filter on your resource collection operation.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
                .summary)
        }
        MakeCommand::MakeTest(args) => {
            let MakeTestArgs {
                resource,
                path,
                dir,
                force,
            } = *args;
            let src_dir = dir
                .parent()
                .map_or_else(|| PathBuf::from("src"), |p| p.join("src"));
            let (_, index) = discover_index_for_dir(&src_dir);
            let opts =
                resolve_test_interactive(&mut prompter, &index, resource, None, path, dir, force)?;
            let pascal = to_pascal_case(&opts.resource);
            let files = generate_test_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create integration test for `{pascal}`"),
                &opts.dir,
                &files,
                None,
                &["Run `cargo test` to execute the generated HTTP integration tests.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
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
            let project_dir = dir
                .or_else(|| {
                    seeds_dir
                        .as_deref()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                })
                .or_else(|| ProjectContext::discover(None, None).ok().map(|p| p.root))
                .unwrap_or_else(|| PathBuf::from("."));
            let (_, index) = discover_index_for_dir(&project_dir.join("src"));
            let opts = resolve_seeder_interactive(
                &mut prompter,
                &index,
                name,
                sql,
                rust,
                table,
                project_dir,
                force,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let files = generate_seeder_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create seeder `{pascal}`"),
                &opts.project_dir,
                &files,
                None,
                &["Run `veyrheim db:seed` to execute SQL seed scripts.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(&mut prompter, &console, opts.force, ctx.yes)?
                .summary)
        }
        MakeCommand::MakeMigration(args) => {
            let MakeMigrationArgs {
                name,
                dir,
                project_dir,
                package,
            } = *args;
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref()).ok();
            let index = project
                .as_ref()
                .map_or_else(ProjectIndex::discover_cwd, ProjectIndex::from_project);
            let resolved_name = resolve_migration_name_interactive(&mut prompter, &index, name)?;
            run_generate_migration(
                &resolved_name,
                dir.as_deref(),
                project_dir.as_deref(),
                package.as_deref(),
                ctx.theme,
            )
        }
    }
}

async fn run_resource_follow_up(
    prompter: &mut dyn Prompter,
    console: &Console,
    pascal: &str,
    src_dir: &Path,
    project: Option<&ProjectContext>,
    ctx: ExecContext,
) -> Result<String> {
    let snake = to_snake_case(pascal);
    let project_root = project
        .map(|p| p.root.clone())
        .or_else(|| src_dir.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));

    let mut actions = vec![FollowUpAction::Done];
    if project.is_some_and(|p| p.database_url.is_some()) {
        actions.push(FollowUpAction::RunMigrationsDiff);
    } else {
        actions.push(FollowUpAction::MakeMigration {
            suggested_name: format!("create_{snake}s"),
        });
    }
    let test_file = project_root.join("tests").join(format!("{snake}_http.rs"));
    if !test_file.exists() {
        actions.push(FollowUpAction::MakeTest {
            resource: pascal.to_owned(),
        });
    }
    actions.push(FollowUpAction::MakeSeeder {
        name: pascal.to_owned(),
    });

    let picked = prompt_follow_up(prompter, &actions)?;
    execute_follow_up(picked, prompter, console, &project_root, project, ctx).await
}

async fn run_entity_follow_up(
    prompter: &mut dyn Prompter,
    console: &Console,
    pascal: &str,
    src_dir: &Path,
    project: Option<&ProjectContext>,
    ctx: ExecContext,
) -> Result<String> {
    let snake = to_snake_case(pascal);
    let project_root = project
        .map(|p| p.root.clone())
        .or_else(|| src_dir.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));

    let mut actions = vec![FollowUpAction::Done];
    if project.is_some_and(|p| p.database_url.is_some()) {
        actions.push(FollowUpAction::RunMigrationsDiff);
    } else {
        actions.push(FollowUpAction::MakeMigration {
            suggested_name: format!("create_{snake}s"),
        });
    }
    actions.push(FollowUpAction::MakeSeeder {
        name: pascal.to_owned(),
    });

    let picked = prompt_follow_up(prompter, &actions)?;
    execute_follow_up(picked, prompter, console, &project_root, project, ctx).await
}

async fn execute_follow_up(
    action: FollowUpAction,
    prompter: &mut dyn Prompter,
    console: &Console,
    project_root: &Path,
    project: Option<&ProjectContext>,
    ctx: ExecContext,
) -> Result<String> {
    match action {
        FollowUpAction::Done => Ok(String::new()),
        FollowUpAction::RunMigrationsDiff => {
            let Some(proj) = project else {
                return Ok(
                    console.render_warning("Could not locate Cargo project for `migrations:diff`.")
                );
            };
            let url = resolve_database_url(None, Some(proj))?;
            let spinner = Spinner::start("Diffing schema against database...", !ctx.no_interaction);
            let res = Box::pin(generate_diff_migration_styled(
                proj, &url, None, false, ctx.theme,
            ))
            .await;
            spinner.finish_and_clear();
            res
        }
        FollowUpAction::MakeMigration { suggested_name } => run_generate_migration(
            &suggested_name,
            None,
            Some(project_root),
            project.and_then(|p| p.package_name.as_deref()),
            ctx.theme,
        ),
        FollowUpAction::MakeTest { resource } => {
            let (_, index) = discover_index_for_dir(&project_root.join("src"));
            let opts = resolve_test_interactive(
                prompter,
                &index,
                Some(resource),
                None,
                None,
                project_root.join("tests"),
                false,
            )?;
            let pascal = to_pascal_case(&opts.resource);
            let files = generate_test_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create integration test for `{pascal}`"),
                &opts.dir,
                &files,
                None,
                &["Run `cargo test` to execute the generated HTTP integration tests.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(prompter, console, opts.force, ctx.yes)?
                .summary)
        }
        FollowUpAction::MakeSeeder { name } => {
            let (_, index) = discover_index_for_dir(&project_root.join("src"));
            let opts = resolve_seeder_interactive(
                prompter,
                &index,
                Some(name),
                false,
                false,
                None,
                project_root.to_path_buf(),
                false,
            )?;
            let pascal = to_pascal_case(&opts.name);
            let files = generate_seeder_files(&opts)?;
            let plan = plan_from_generated(
                format!("Create seeder `{pascal}`"),
                &opts.project_dir,
                &files,
                None,
                &["Run `veyrheim db:seed` to execute SQL seed scripts.".to_owned()],
            )?;
            Ok(plan
                .confirm_and_apply(prompter, console, opts.force, ctx.yes)?
                .summary)
        }
    }
}

async fn dispatch_db(cmd: DatabaseCommand, ctx: ExecContext) -> Result<String> {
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
            Box::pin(run_query_styled(&url, &sql, fmt, ctx.theme)).await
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
            let spinner = Spinner::start(
                "Validating database schema...",
                !ctx.no_interaction && fmt != OutputFormat::Json,
            );
            let res = Box::pin(validate_schema_styled(&project, &url, fmt, ctx.theme)).await;
            spinner.finish_and_clear();
            let (report, is_valid) = res?;
            if is_valid {
                Ok(report)
            } else {
                bail!("{report}")
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn dispatch_migrations(cmd: MigrationsCommand, ctx: ExecContext) -> Result<String> {
    match cmd {
        MigrationsCommand::MigrationsGenerate {
            name,
            dir,
            project_dir,
            package,
        } => {
            let mut prompter = ctx.prompter();
            let project = ProjectContext::discover(project_dir.as_deref(), package.as_deref()).ok();
            let index = project
                .as_ref()
                .map_or_else(ProjectIndex::discover_cwd, ProjectIndex::from_project);
            let resolved_name = resolve_migration_name_interactive(&mut prompter, &index, name)?;
            run_generate_migration(
                &resolved_name,
                dir.as_deref(),
                project_dir.as_deref(),
                package.as_deref(),
                ctx.theme,
            )
        }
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
            let spinner =
                Spinner::start("Diffing entities against database...", !ctx.no_interaction);
            let res = Box::pin(generate_diff_migration_styled(
                &project,
                &url,
                name.as_deref(),
                dry_run,
                ctx.theme,
            ))
            .await;
            spinner.finish_and_clear();
            res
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
            let spinner = Spinner::start(
                if dry_run {
                    "Previewing pending migrations..."
                } else {
                    "Applying pending migrations..."
                },
                !ctx.no_interaction,
            );
            let res = Box::pin(migrate_up(&url, &migrations_dir, steps, dry_run)).await;
            spinner.finish_and_clear();
            let report = res?;
            Ok(format_migration_run_report("Applied", &report, ctx.theme))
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
            let spinner = Spinner::start(
                if dry_run {
                    "Previewing migration rollback..."
                } else {
                    "Rolling back migrations..."
                },
                !ctx.no_interaction,
            );
            let res = Box::pin(migrate_down(&url, &migrations_dir, steps, dry_run)).await;
            spinner.finish_and_clear();
            let report = res?;
            Ok(format_migration_run_report(
                "Rolled back",
                &report,
                ctx.theme,
            ))
        }
        MigrationsCommand::MigrationsStatus { dir, format, db } => {
            let fmt = OutputFormat::parse(&format)?;
            let project = discover_optional_project(&db);
            let url = resolve_database_url(db.database_url.as_deref(), project.as_ref())?;
            let migrations_dir = resolve_migrations_dir(dir.as_deref(), project.as_ref());
            let report = Box::pin(migration_status(&url, &migrations_dir)).await?;
            render_migration_status_styled(&report, fmt, ctx.theme)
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
            let spinner =
                Spinner::start("Rebuilding database from scratch...", !ctx.no_interaction);
            let res = Box::pin(migrate_fresh(
                &url,
                &migrations_dir,
                force,
                effective_seeds.as_deref(),
            ))
            .await;
            spinner.finish_and_clear();
            res
        }
    }
}

async fn run_generate_ts(
    input: Option<&str>,
    output: &str,
    client_name: String,
    types_only: bool,
    inspect: &InspectArgs,
    ctx: ExecContext,
) -> Result<String> {
    let openapi = if let Some(src) = input {
        load_openapi_json(src).await?
    } else {
        let inspected = introspect(inspect, !ctx.no_interaction && output != "-").await?;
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
    Ok(ctx.console().render_success(&format!(
        "Generated TypeScript client and types at `{}` ({} bytes).",
        out_path.display(),
        ts.len()
    )))
}

async fn introspect(args: &InspectArgs, spinner_enabled: bool) -> Result<InspectResult> {
    let project = ProjectContext::discover(args.project_dir.as_deref(), args.package.as_deref())?;
    let spinner = Spinner::start(
        "Introspecting Veyrheim application...",
        spinner_enabled && !args.static_only,
    );
    let res = inspect_project(&project, &args.to_options()).await;
    spinner.finish_and_clear();
    res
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
    theme: Theme,
) -> Result<String> {
    let project = ProjectContext::discover(project_dir, package).ok();
    let migrations_dir = resolve_migrations_dir(dir, project.as_ref());
    let path = generate_migration(&migrations_dir, name, None, None)?;
    Ok(Console::new(theme, false)
        .render_success(&format!("Generated migration at `{}`.", path.display())))
}

fn format_migration_run_report(verb: &str, report: &MigrationRunReport, theme: Theme) -> String {
    let console = Console::new(theme, false);
    if report.executed.is_empty() {
        return console.render_note("No migrations to run.");
    }
    let mut out = if report.dry_run {
        console.render_note(&format!(
            "Dry run: would process {} migration(s):",
            report.executed.len()
        ))
    } else {
        console.render_success(&format!("{verb} {} migration(s):", report.executed.len()))
    };
    for name in &report.executed {
        let _ = writeln!(out, "  {} {}", theme.accent("▸"), theme.path(name));
    }
    if report.dry_run && !report.preview_sql.is_empty() {
        for (version, sql) in &report.preview_sql {
            let _ = writeln!(out, "\n{}", theme.heading(&format!("-- {version}")));
            out.push_str(&theme.highlight_sql(sql));
            if !sql.ends_with('\n') {
                out.push('\n');
            }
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

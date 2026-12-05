//! Library backing the `veyrheim` CLI.
//!
//! Provides a Symfony Console and `MakerBundle` inspired developer experience with Veyrheim brand
//! styling, colon-segment command abbreviations, a categorized command overview, dynamic shell
//! completions, project-aware guided makers with diff previews, and SQL-first migrations.
//!
//! Command groups:
//!
//! - **General**: `list`, `about`, `doctor`, `completions`.
//! - **Lifecycle**: `new`, `serve`, `build`, `start`.
//! - **Inspection & Debug**: `route:list`, `route:match`, `debug:resource`, `debug:security`,
//!   `debug:state`, `openapi:export`, `hydra:export`, `cache:purge`.
//! - **Make (Code Generation)**: `make:resource`, `make:entity`, `make:mapper`, `make:provider`,
//!   `make:processor`, `make:dto`, `make:voter`, `make:authenticator`, `make:hook`, `make:filter`,
//!   `make:test`, `make:seeder`, `make:migration`.
//! - **Database**: `db:create`, `db:drop`, `db:query`, `db:seed`, `db:schema:validate`.
//! - **Migrations**: `migrations:generate`, `migrations:diff`, `migrations:migrate`,
//!   `migrations:rollback`, `migrations:status`, `migrations:fresh`.
//! - **Codegen**: `generate:ts`.

pub mod cli;
pub mod completions;
pub mod console;
pub mod db;
pub mod inspect;
pub mod inspect_cmds;
pub mod lifecycle;
pub mod makers;
pub mod naming;
pub mod output;
pub mod project;
pub mod project_index;
pub mod prompt;
pub mod resolver;
pub mod scaffold_project;
pub mod scaffold_resource;
pub mod theme;
pub mod ts_codegen;
pub mod wiring;

pub use cli::{
    Cli, CodegenCommand, Command, DatabaseCommand, DbArgs, GeneralCommand, InspectArgs,
    InspectCommand, LifecycleCommand, MakeCommand, MigrationsCommand, execute,
};
pub use completions::{CompletionShell, generate_completions};
pub use console::{Console, Spinner};
pub use inspect::{InspectOptions, InspectResult, inspect_project, inspect_static};
pub use output::OutputFormat;
pub use project::{ProjectContext, ToolchainInfo};
pub use project_index::{IndexedEntity, IndexedField, IndexedResource, ProjectIndex};
pub use prompt::{InquirePrompter, PromptCancelled, SelectItem, TextPrompt};
pub use resolver::{CommandGroup, CommandSpec, ResolveOutcome, resolve_command_name, rewrite_argv};
pub use scaffold_project::{
    DbKind, NewProjectOptions, ProjectScaffoldSpec, create_project, create_project_for_spec,
    generate_project_files, generate_project_files_for_spec,
};
pub use scaffold_resource::{
    FieldSpec, GeneratedFile, IdType, MakeResourceOptions, OperationKind, create_resource,
    generate_resource_files,
};
pub use theme::{ColorMode, Theme};
pub use ts_codegen::{TsCodegenOptions, generate_typescript_from_openapi};

/// CLI package version string.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_cli::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

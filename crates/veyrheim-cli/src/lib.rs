//! Library backing the `veyrheim` CLI.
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
pub mod db;
pub mod inspect;
pub mod inspect_cmds;
pub mod lifecycle;
pub mod makers;
pub mod naming;
pub mod output;
pub mod project;
pub mod prompt;
pub mod scaffold_project;
pub mod scaffold_resource;
pub mod ts_codegen;
pub mod wiring;

pub use cli::{
    Cli, CodegenCommand, Command, DatabaseCommand, DbArgs, GeneralCommand, InspectArgs,
    InspectCommand, LifecycleCommand, MakeCommand, MigrationsCommand, execute,
};
pub use completions::{CompletionShell, generate_completions};
pub use inspect::{InspectOptions, InspectResult, inspect_project, inspect_static};
pub use output::OutputFormat;
pub use project::{ProjectContext, ToolchainInfo};
pub use scaffold_project::{
    DbKind, NewProjectOptions, ProjectScaffoldSpec, create_project, create_project_for_spec,
    generate_project_files, generate_project_files_for_spec,
};
pub use scaffold_resource::{
    FieldSpec, GeneratedFile, IdType, MakeResourceOptions, OperationKind, create_resource,
    generate_resource_files,
};
pub use ts_codegen::{TsCodegenOptions, generate_typescript_from_openapi};

/// CLI package version string.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_cli::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

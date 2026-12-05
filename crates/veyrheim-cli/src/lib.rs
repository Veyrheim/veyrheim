//! Library backing the `veyrheim` CLI.
//!
//! Commands:
//!
//! - `veyrheim new` — scaffold a new Veyrheim Edition 2024 project (`scaffold_project`).
//! - `veyrheim make:resource` — generate a pure API resource contract plus explicit provider and
//!   processor skeletons (with optional `--seaorm` entity/mapper/query helpers)
//!   (`scaffold_resource`).
//! - `veyrheim generate:ts` — generate TypeScript interfaces and a typed JSON-LD / Hydra `fetch`
//!   client from an OpenAPI 3.1 JSON document (`ts_codegen`).

pub mod cli;
pub mod naming;
pub mod scaffold_project;
pub mod scaffold_resource;
pub mod ts_codegen;

pub use cli::{Cli, Command, execute};
pub use scaffold_project::{NewProjectOptions, create_project, generate_project_files};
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

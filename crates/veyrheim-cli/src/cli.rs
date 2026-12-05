//! Command-line argument parsing and dispatch for the `veyrheim` binary.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::Value;

use crate::naming::{to_kebab_case, to_pascal_case, to_snake_case};
use crate::scaffold_project::{NewProjectOptions, create_project};
use crate::scaffold_resource::{
    FieldSpec, IdType, MakeResourceOptions, OperationKind, create_resource,
};
use crate::ts_codegen::{TsCodegenOptions, generate_typescript_from_openapi};

/// Command-line scaffolding and code-generation tool for **Veyrheim**.
#[derive(Debug, Parser)]
#[command(name = "veyrheim", version, about, long_about = None)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Top-level `veyrheim` CLI subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scaffold a new Veyrheim Edition 2024 API project.
    New {
        /// Cargo package name (e.g. `my-store-api`).
        name: String,
        /// Target project directory (defaults to `./<kebab-name>`).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Name of the starter resource (defaults to `Item`).
        #[arg(long, default_value = "Item")]
        resource: String,
        /// Include SeaORM entity, mapper, and SQLite bootstrap boilerplate.
        #[arg(long)]
        seaorm: bool,
        /// Default HTTP listening port in `src/main.rs`.
        #[arg(long, default_value_t = 3000)]
        port: u16,
        /// Overwrite existing files if present.
        #[arg(long)]
        force: bool,
    },

    /// Generate a vertical resource slice (pure API contract + explicit providers/processors).
    #[command(name = "make:resource", visible_alias = "make-resource")]
    MakeResource {
        /// Resource struct name in `PascalCase` (e.g. `Article`).
        name: String,
        /// Explicit collection base path (defaults to `/<plural-kebab-name>`).
        #[arg(long)]
        path: Option<String>,
        /// Parent source directory where `<snake_name>/` will be created.
        #[arg(long, default_value = "src")]
        dir: PathBuf,
        /// Primary identifier type: `uuid` (UUID v7), `i32`, or `string`.
        #[arg(long, default_value = "uuid")]
        id_type: String,
        /// Comma-separated operations (`get,get_collection,post,put,patch,delete`).
        #[arg(long, default_value = "get,get_collection,post,put,patch,delete")]
        operations: String,
        /// Comma-separated field definitions (`title:String,pages:i32,summary:Option<String>`).
        #[arg(long)]
        fields: Option<String>,
        /// Generate SeaORM entity, mapper, and `veyrheim::seaorm` provider/processor skeletons.
        #[arg(long)]
        seaorm: bool,
        /// Overwrite existing files if present.
        #[arg(long)]
        force: bool,
    },

    /// Generate TypeScript interfaces and a typed JSON-LD / Hydra client from OpenAPI 3.1.
    #[command(name = "generate:ts", visible_alias = "generate-ts")]
    GenerateTs {
        /// Path to an OpenAPI 3.1 JSON file or an `http://`/`https://` URL (e.g. `http://127.0.0.1:3000/docs.json`).
        #[arg(short, long)]
        input: String,
        /// Output `.ts` file path, or `-` to print to stdout.
        #[arg(short, long, default_value = "-")]
        output: String,
        /// Generated TypeScript client class name.
        #[arg(long, default_value = "ApiClient")]
        client_name: String,
        /// Emit only TypeScript interfaces/types without the `fetch` client class.
        #[arg(long)]
        types_only: bool,
    },
}

/// Executes a parsed [`Cli`] command and returns a human-readable summary message.
///
/// # Errors
///
/// Returns an error if input parsing, HTTP fetching, scaffolding, or file I/O fails.
pub async fn execute(cli: Cli) -> Result<String> {
    match cli.command {
        Command::New {
            name,
            dir,
            resource,
            seaorm,
            port,
            force,
        } => run_new(&name, dir, resource, seaorm, port, force),
        Command::MakeResource {
            name,
            path,
            dir,
            id_type,
            operations,
            fields,
            seaorm,
            force,
        } => run_make_resource(
            name,
            path,
            dir,
            &id_type,
            &operations,
            fields,
            seaorm,
            force,
        ),
        Command::GenerateTs {
            input,
            output,
            client_name,
            types_only,
        } => run_generate_ts(&input, &output, client_name, types_only).await,
    }
}

fn run_new(
    name: &str,
    dir: Option<PathBuf>,
    resource: String,
    seaorm: bool,
    port: u16,
    force: bool,
) -> Result<String> {
    let destination = dir.unwrap_or_else(|| PathBuf::from(to_kebab_case(name)));
    let written = create_project(&NewProjectOptions {
        name: name.to_owned(),
        destination: destination.clone(),
        resource,
        seaorm,
        port,
        force,
    })?;
    Ok(format!(
        "Created Veyrheim project `{}` in `{}` ({} files).\nNext steps:\n  cd {}\n  cargo test\n  cargo run",
        to_kebab_case(name),
        destination.display(),
        written.len(),
        destination.display()
    ))
}

#[allow(clippy::too_many_arguments)]
fn run_make_resource(
    name: String,
    path: Option<String>,
    dir: PathBuf,
    id_type: &str,
    operations: &str,
    fields: Option<String>,
    seaorm: bool,
    force: bool,
) -> Result<String> {
    let id_type = IdType::parse(id_type)?;
    let operations = OperationKind::parse_csv(operations)?;
    let fields = match fields {
        Some(raw) => FieldSpec::parse_csv(&raw)?,
        None => Vec::new(),
    };
    let pascal = to_pascal_case(&name);
    let snake = to_snake_case(&pascal);
    let written = create_resource(&MakeResourceOptions {
        name,
        path,
        dir,
        id_type,
        operations,
        fields,
        seaorm,
        force,
    })?;
    let state_hint = if seaorm {
        "  // Ensure `.state(db)` (sea_orm::DatabaseConnection) is registered on App".to_owned()
    } else {
        format!("  .state({snake}::store::{pascal}Store::default())")
    };
    let files_list = written
        .iter()
        .map(|p| format!("  - {}", p.display()))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!(
        "Generated `{pascal}` resource ({} files):\n{files_list}\n\nWire it in `src/lib.rs`:\n  pub mod {snake};\n{state_hint}\n  .resource::<{snake}::{pascal}>()",
        written.len()
    ))
}

async fn run_generate_ts(
    input: &str,
    output: &str,
    client_name: String,
    types_only: bool,
) -> Result<String> {
    let openapi = load_openapi_json(input).await?;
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

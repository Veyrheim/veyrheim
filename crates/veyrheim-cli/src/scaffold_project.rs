//! Scaffolding generator for `veyrheim new`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_kebab_case, to_pascal_case, to_snake_case};
use crate::scaffold_resource::{
    FieldSpec, GeneratedFile, IdType, MakeResourceOptions, OperationKind, generate_resource_files,
    write_generated_files,
};

/// Configuration for `veyrheim new`.
#[derive(Debug, Clone)]
pub struct NewProjectOptions {
    /// Cargo package name (e.g. `my-api`).
    pub name: String,
    /// Directory where the project folder will be created.
    pub destination: PathBuf,
    /// Starter resource name (defaults to `Item`).
    pub resource: String,
    /// Include SeaORM dependencies and SQLite bootstrap boilerplate.
    pub seaorm: bool,
    /// Default HTTP listening port in `src/main.rs`.
    pub port: u16,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Renders all files for a new Veyrheim project without touching disk.
///
/// # Errors
///
/// Returns an error if the package name or starter resource name is invalid.
pub fn generate_project_files(opts: &NewProjectOptions) -> Result<Vec<GeneratedFile>> {
    let pkg_name = to_kebab_case(&opts.name);
    let crate_ident = to_snake_case(&pkg_name);
    if pkg_name.is_empty() || !is_valid_rust_ident(&crate_ident) {
        bail!("invalid project name `{}`", opts.name);
    }

    let resource_pascal = to_pascal_case(&opts.resource);
    let resource_snake = to_snake_case(&resource_pascal);

    let mut files = vec![
        GeneratedFile {
            relative_path: PathBuf::from("Cargo.toml"),
            contents: render_cargo_toml(&pkg_name, opts.seaorm),
        },
        GeneratedFile {
            relative_path: PathBuf::from(".gitignore"),
            contents: "/target\n*.sqlite\n*.sqlite-*\n.env\n".to_owned(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("README.md"),
            contents: render_readme(&pkg_name, &resource_pascal, opts.port),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/lib.rs"),
            contents: render_lib_rs(&pkg_name, &resource_pascal, &resource_snake, opts.seaorm),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/main.rs"),
            contents: render_main_rs(&crate_ident, opts.port, opts.seaorm),
        },
        GeneratedFile {
            relative_path: PathBuf::from("tests/api_test.rs"),
            contents: render_integration_test(&crate_ident, &resource_pascal, opts.seaorm),
        },
    ];

    let resource_files = generate_resource_files(&MakeResourceOptions {
        name: resource_pascal,
        path: None,
        dir: PathBuf::from("src"),
        id_type: IdType::Uuid,
        operations: OperationKind::ALL.to_vec(),
        fields: vec![
            FieldSpec {
                name: "name".to_owned(),
                rust_type: "String".to_owned(),
            },
            FieldSpec {
                name: "description".to_owned(),
                rust_type: "Option<String>".to_owned(),
            },
        ],
        seaorm: opts.seaorm,
        force: opts.force,
    })?;

    for rf in resource_files {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("src").join(rf.relative_path),
            contents: rf.contents,
        });
    }

    Ok(files)
}

/// Creates a new Veyrheim project on disk at `opts.destination`.
///
/// # Errors
///
/// Returns an error if generation fails, files already exist (without `--force`), or I/O fails.
pub fn create_project(opts: &NewProjectOptions) -> Result<Vec<PathBuf>> {
    let files = generate_project_files(opts)?;
    write_generated_files(&opts.destination, &files, opts.force)
}

fn render_cargo_toml(pkg_name: &str, seaorm: bool) -> String {
    let veyrheim_features = if seaorm {
        r#"["openapi", "swagger-ui", "redoc", "scalar", "seaorm"]"#
    } else {
        r#"["openapi", "swagger-ui", "redoc", "scalar"]"#
    };
    let seaorm_dep = if seaorm {
        "sea-orm = { version = \"2.0\", features = [\"sqlx-sqlite\", \"runtime-tokio-rustls\", \"macros\", \"with-uuid\"] }\n"
    } else {
        ""
    };
    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.94"

[dependencies]
axum = "0.8"
garde = {{ version = "0.23", features = ["derive"] }}
{seaorm_dep}serde = {{ version = "1", features = ["derive"] }}
tokio = {{ version = "1", features = ["macros", "rt-multi-thread", "net"] }}
tracing = "0.1"
tracing-subscriber = {{ version = "0.3", features = ["env-filter"] }}
uuid = {{ version = "1", features = ["serde", "v7"] }}
veyrheim = {{ version = "0.1", features = {veyrheim_features} }}

[dev-dependencies]
serde_json = "1"
veyrheim-test = "0.1"
"#
    )
}

fn render_readme(pkg_name: &str, resource_pascal: &str, port: u16) -> String {
    format!(
        r"# {pkg_name}

A JSON-LD / Hydra REST API powered by **Veyrheim**.

## Running locally

```bash
cargo run
```

Endpoints:

- Hydra Entrypoint: `http://127.0.0.1:{port}/`
- Hydra API Documentation: `http://127.0.0.1:{port}/docs.jsonld`
- OpenAPI 3.1 JSON: `http://127.0.0.1:{port}/docs.json`
- Swagger UI: `http://127.0.0.1:{port}/docs`
- ReDoc: `http://127.0.0.1:{port}/redoc`
- Scalar: `http://127.0.0.1:{port}/scalar`

## Starter Resource

Inspect `{resource_pascal}` in `src/` and run `cargo test` to exercise the full JSON-LD
pipeline via `veyrheim-test`.
"
    )
}

fn render_lib_rs(
    pkg_name: &str,
    resource_pascal: &str,
    resource_snake: &str,
    seaorm: bool,
) -> String {
    if seaorm {
        format!(
            r#"//! `{pkg_name}` Veyrheim API application.

pub mod {resource_snake};

use sea_orm::{{ConnectionTrait, Database, DatabaseConnection, DbErr, Schema}};
use veyrheim::{{App, BuiltApp, OpenApiInfo, StartupError}};

use crate::{resource_snake}::{resource_pascal};

/// Connects to `database_url` and creates tables if missing.
pub async fn init_db(database_url: &str) -> Result<DatabaseConnection, DbErr> {{
    let db = Database::connect(database_url).await?;
    let backend = db.get_database_backend();
    let schema = Schema::new(backend);
    let mut stmt = schema.create_table_from_entity({resource_snake}::entity::Entity);
    stmt.if_not_exists();
    db.execute(&stmt).await?;
    Ok(db)
}}

/// Builds the complete Veyrheim [`BuiltApp`] router.
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, StartupError> {{
    App::new()
        .title("{pkg_name}")
        .openapi_info(OpenApiInfo::new("{pkg_name}", "0.1.0"))
        .docs_path("/docs")
        .redoc_path("/redoc")
        .scalar_path("/scalar")
        .state(db)
        .resource::<{resource_pascal}>()
        .build()
}}
"#
        )
    } else {
        format!(
            r#"//! `{pkg_name}` Veyrheim API application.

pub mod {resource_snake};

use veyrheim::{{App, BuiltApp, OpenApiInfo, StartupError}};

use crate::{resource_snake}::store::{resource_pascal}Store;
use crate::{resource_snake}::{resource_pascal};

/// Builds the complete Veyrheim [`BuiltApp`] router.
pub fn build_app() -> Result<BuiltApp, StartupError> {{
    App::new()
        .title("{pkg_name}")
        .openapi_info(OpenApiInfo::new("{pkg_name}", "0.1.0"))
        .docs_path("/docs")
        .redoc_path("/redoc")
        .scalar_path("/scalar")
        .state({resource_pascal}Store::default())
        .resource::<{resource_pascal}>()
        .build()
}}
"#
        )
    }
}

fn render_main_rs(crate_ident: &str, port: u16, seaorm: bool) -> String {
    let app_init = if seaorm {
        format!(
            r#"    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite::memory:".to_owned());
    let db = {crate_ident}::init_db(&database_url).await?;
    let app = {crate_ident}::build_app(db)?;"#
        )
    } else {
        format!("    let app = {crate_ident}::build_app()?;")
    };

    format!(
        r#"//! Binary entry point for `{crate_ident}`.

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("{crate_ident}=info,tower_http=info,warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let addr = std::env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:{port}".to_owned());
{app_init}

    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("Listening on http://{{addr}} (docs: http://{{addr}}/docs)");
    axum::serve(listener, app.into_router()).await?;
    Ok(())
}}
"#
    )
}

fn render_integration_test(crate_ident: &str, resource_pascal: &str, seaorm: bool) -> String {
    let resource_snake = to_snake_case(resource_pascal);
    let path = format!(
        "/{}",
        crate::naming::pluralize(&to_kebab_case(resource_pascal))
    );
    let build_line = if seaorm {
        format!(
            r#"    let db = {crate_ident}::init_db("sqlite::memory:").await.expect("init sqlite");
    let app = {crate_ident}::build_app(db).expect("build app");"#
        )
    } else {
        format!("    let app = {crate_ident}::build_app().expect(\"build app\");")
    };

    format!(
        r#"//! End-to-end JSON-LD / Hydra API smoke tests.

use serde_json::json;
use veyrheim_test::TestClient;
use {crate_ident}::{resource_snake}::{resource_pascal};

#[tokio::test]
async fn crud_round_trip() {{
{build_line}
    let client = TestClient::from_app(app);

    let created = client
        .post("{path}", &json!({{ "name": "First {resource_pascal}", "description": "Starter item" }}))
        .await;
    created
        .assert_created()
        .assert_jsonld_content_type()
        .assert_matches_resource_schema::<{resource_pascal}>()
        .assert_json_contains(&json!({{ "name": "First {resource_pascal}" }}));

    let iri = created.json()["@id"].as_str().unwrap().to_owned();

    client
        .get("{path}")
        .await
        .assert_ok()
        .assert_matches_collection_schema::<{resource_pascal}>()
        .assert_hydra_collection(Some(1), 1);

    client
        .patch(&iri, &json!({{ "description": null }}))
        .await
        .assert_ok()
        .assert_json_contains(&json!({{ "description": null }}));

    client.delete(&iri).await.assert_no_content();
    client.get(&iri).await.assert_hydra_error(404);
}}
"#
    )
}

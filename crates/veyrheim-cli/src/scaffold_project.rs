//! Scaffolding generator for `veyrheim new`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::prompt::Prompter;
use crate::scaffold_resource::{
    FieldSpec, GeneratedFile, MakeResourceOptions, OperationKind, generate_resource_files,
    write_generated_files,
};

/// Database backend template for `veyrheim new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DbKind {
    /// SQLite via `sea-orm` (`sqlx-sqlite`).
    #[default]
    Sqlite,
    /// PostgreSQL via `sea-orm` (`sqlx-postgres`).
    Postgres,
    /// MySQL / MariaDB via `sea-orm` (`sqlx-mysql`).
    Mysql,
}

impl From<DbKind> for crate::db::DbBackendKind {
    fn from(kind: DbKind) -> Self {
        match kind {
            DbKind::Sqlite => Self::Sqlite,
            DbKind::Postgres => Self::Postgres,
            DbKind::Mysql => Self::Mysql,
        }
    }
}

impl DbKind {
    /// Parses a CLI database backend flag (`sqlite`, `postgres`, or `mysql`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not a supported database backend.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sqlite" | "sqlite3" => Ok(Self::Sqlite),
            "postgres" | "postgresql" | "pg" => Ok(Self::Postgres),
            "mysql" | "mariadb" => Ok(Self::Mysql),
            other => bail!(
                "unsupported database backend `{other}`; expected `sqlite`, `postgres`, or `mysql`"
            ),
        }
    }

    /// Returns the canonical lowercase name of this backend.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }

    /// Returns the default `DATABASE_URL` for local development.
    pub fn default_database_url(self, pkg_name: &str) -> String {
        let db_name = to_snake_case(pkg_name);
        match self {
            Self::Sqlite => format!("sqlite://{db_name}.sqlite?mode=rwc"),
            Self::Postgres => format!("postgres://postgres:postgres@127.0.0.1:5432/{db_name}"),
            Self::Mysql => format!("mysql://root:root@127.0.0.1:3306/{db_name}"),
        }
    }

    /// Returns the `sea-orm` `SQLx` driver Cargo feature for this backend.
    pub const fn sea_orm_driver_feature(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlx-sqlite",
            Self::Postgres => "sqlx-postgres",
            Self::Mysql => "sqlx-mysql",
        }
    }
}

/// Full multi-database specification for `veyrheim new`.
#[derive(Debug, Clone)]
pub struct ProjectScaffoldSpec {
    /// Cargo package name (e.g. `my-api`).
    pub name: String,
    /// Directory where the project folder will be created.
    pub destination: PathBuf,
    /// Optional starter resource name (when `None`, scaffolds an empty API project).
    pub resource: Option<String>,
    /// Database backend (`sqlite`, `postgres`, or `mysql`).
    pub db: DbKind,
    /// Default HTTP listening port in `src/main.rs`.
    pub port: u16,
    /// Optional local path to a `veyrheim/crates` directory (for unreleased local testing).
    pub veyrheim_path: Option<PathBuf>,
    /// Overwrite existing files if present.
    pub force: bool,
}

#[derive(Debug, Clone)]
struct StarterResource {
    pascal: String,
    snake: String,
    plural_snake: String,
}

/// Resolves a [`ProjectScaffoldSpec`] interactively when `prompter.is_interactive()` is `true`
/// and CLI arguments are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_new_project_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    destination: Option<PathBuf>,
    resource: Option<String>,
    db: Option<String>,
    port: Option<u16>,
    force: bool,
) -> Result<ProjectScaffoldSpec> {
    let resolved_name = match name {
        Some(n) => n,
        None => prompter.text("Project name (kebab-case, e.g. my-api)", None)?,
    };
    let resolved_destination = destination.unwrap_or_else(|| PathBuf::from(&resolved_name));

    let resolved_resource = resource
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty());

    let resolved_db = match db {
        Some(raw) => DbKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx = prompter.select("Database backend", &["sqlite", "postgres", "mysql"], 0)?;
            match idx {
                1 => DbKind::Postgres,
                2 => DbKind::Mysql,
                _ => DbKind::Sqlite,
            }
        }
        None => DbKind::Sqlite,
    };

    let resolved_port = match port {
        Some(p) => p,
        None if prompter.is_interactive() => {
            let raw = prompter.text("Default HTTP port", Some("3000"))?;
            raw.parse::<u16>()
                .map_err(|_| anyhow::anyhow!("invalid port `{raw}` (expected 1..=65535)"))?
        }
        None => 3000,
    };

    Ok(ProjectScaffoldSpec {
        name: resolved_name,
        destination: resolved_destination,
        resource: resolved_resource,
        db: resolved_db,
        port: resolved_port,
        veyrheim_path: None,
        force,
    })
}

/// Renders all files for a [`ProjectScaffoldSpec`] without touching disk.
///
/// # Errors
///
/// Returns an error if the package name or starter resource name is invalid.
pub fn generate_project_files_for_spec(spec: &ProjectScaffoldSpec) -> Result<Vec<GeneratedFile>> {
    let pkg_name = to_kebab_case(&spec.name);
    let crate_ident = to_snake_case(&pkg_name);
    if pkg_name.is_empty() || !is_valid_rust_ident(&crate_ident) {
        bail!("invalid project name `{}`", spec.name);
    }

    let starter = match spec.resource.as_deref() {
        Some(raw_resource) => {
            let pascal = to_pascal_case(raw_resource);
            if pascal.is_empty() || !is_valid_rust_ident(&pascal) {
                bail!("invalid starter resource name `{raw_resource}`");
            }
            let snake = to_snake_case(&pascal);
            let plural_snake = pluralize(&snake);
            Some(StarterResource {
                pascal,
                snake,
                plural_snake,
            })
        }
        None => None,
    };

    let env_contents = render_env_file(&pkg_name, &crate_ident, spec.port, spec.db);

    let mut files = vec![
        GeneratedFile {
            relative_path: PathBuf::from("Cargo.toml"),
            contents: render_cargo_toml(&pkg_name, spec.db, spec.veyrheim_path.as_deref()),
        },
        GeneratedFile {
            relative_path: PathBuf::from(".env.example"),
            contents: env_contents.clone(),
        },
        GeneratedFile {
            relative_path: PathBuf::from(".env"),
            contents: env_contents,
        },
        GeneratedFile {
            relative_path: PathBuf::from(".gitignore"),
            contents: "/target\n*.sqlite\n*.sqlite-*\n.env\n.env.local\n".to_owned(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("README.md"),
            contents: render_readme(&pkg_name, starter.as_ref(), spec.port, spec.db),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/lib.rs"),
            contents: render_lib_rs(&pkg_name, starter.as_ref()),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/main.rs"),
            contents: render_main_rs(&crate_ident, spec.port),
        },
        GeneratedFile {
            relative_path: PathBuf::from("tests/api_test.rs"),
            contents: render_integration_test(&crate_ident, starter.as_ref(), spec.db),
        },
        GeneratedFile {
            relative_path: PathBuf::from("seeds/.gitkeep"),
            contents: String::new(),
        },
    ];

    if let Some(compose_contents) = render_compose_yaml(&pkg_name, spec.db) {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("compose.yaml"),
            contents: compose_contents,
        });
    }

    if let Some(starter) = starter {
        files.extend(generate_starter_resource_files(
            &starter, spec.db, spec.force,
        )?);
    } else {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("migrations/.gitkeep"),
            contents: String::new(),
        });
    }

    Ok(files)
}

fn generate_starter_resource_files(
    starter: &StarterResource,
    db: DbKind,
    force: bool,
) -> Result<Vec<GeneratedFile>> {
    let mut files = vec![GeneratedFile {
        relative_path: PathBuf::from(format!(
            "migrations/0001_create_{}.sql",
            starter.plural_snake
        )),
        contents: render_initial_migration(&starter.plural_snake, db),
    }];

    let resource_files = generate_resource_files(&MakeResourceOptions {
        name: starter.pascal.clone(),
        path: None,
        dir: PathBuf::from("src"),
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
        force,
    })?;

    for rf in resource_files {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("src").join(rf.relative_path),
            contents: rf.contents,
        });
    }

    Ok(files)
}

/// Creates a new Veyrheim project on disk for `spec`.
///
/// # Errors
///
/// Returns an error if generation fails, files already exist (without `--force`), or I/O fails.
pub fn create_project_for_spec(spec: &ProjectScaffoldSpec) -> Result<Vec<PathBuf>> {
    let files = generate_project_files_for_spec(spec)?;
    write_generated_files(&spec.destination, &files, spec.force)
}

fn render_cargo_toml(
    pkg_name: &str,
    db: DbKind,
    veyrheim_path: Option<&std::path::Path>,
) -> String {
    let driver = db.sea_orm_driver_feature();
    let (veyrheim_dep, veyrheim_test_dep) = if let Some(crates_dir) = veyrheim_path {
        let v_path = crates_dir.join("veyrheim");
        (
            format!(
                "veyrheim = {{ path = \"{}\", features = [\"openapi\", \"swagger-ui\", \"redoc\", \"scalar\", \"orm\", \"cache\"] }}",
                v_path.display()
            ),
            format!(
                "veyrheim = {{ path = \"{}\", features = [\"test-utils\"] }}",
                v_path.display()
            ),
        )
    } else {
        (
            "veyrheim = { version = \"0.6\", features = [\"openapi\", \"swagger-ui\", \"redoc\", \"scalar\", \"orm\", \"cache\"] }"
                .to_owned(),
            "veyrheim = { version = \"0.6\", features = [\"test-utils\"] }".to_owned(),
        )
    };
    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.94"

[dependencies]
axum = "0.8"
chrono = {{ version = "0.4", features = ["serde"] }}
dotenvy = "0.15"
garde = {{ version = "0.23", features = ["derive", "email", "url", "rust_decimal"] }}
rust_decimal = {{ version = "1", features = ["serde"] }}
sea-orm = {{ version = "2.0", features = ["{driver}", "runtime-tokio-rustls", "macros", "with-chrono", "with-rust_decimal", "with-uuid"] }}
serde = {{ version = "1", features = ["derive"] }}
tokio = {{ version = "1", features = ["macros", "rt-multi-thread", "net"] }}
tracing = "0.1"
tracing-subscriber = {{ version = "0.3", features = ["env-filter"] }}
uuid = {{ version = "1", features = ["serde", "v7"] }}
{veyrheim_dep}

[dev-dependencies]
serde_json = "1"
{veyrheim_test_dep}
"#
    )
}

fn render_env_file(pkg_name: &str, crate_ident: &str, port: u16, db: DbKind) -> String {
    let url = db.default_database_url(pkg_name);
    let mut s =
        format!("BIND_ADDR=127.0.0.1:{port}\nRUST_LOG={crate_ident}=info,tower_http=info,warn\n");
    let _ = writeln!(s, "DATABASE_URL={url}");
    s
}

fn render_compose_yaml(pkg_name: &str, db: DbKind) -> Option<String> {
    let db_name = to_snake_case(pkg_name);
    match db {
        DbKind::Sqlite => None,
        DbKind::Postgres => Some(format!(
            r#"services:
  database:
    image: postgres:17
    environment:
      POSTGRES_USER: postgres
      POSTGRES_PASSWORD: postgres
      POSTGRES_DB: {db_name}
    ports:
      - "${{POSTGRES_PORT:-5432}}:5432"
    volumes:
      - database_data:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U postgres -d {db_name}"]
      interval: 5s
      timeout: 5s
      retries: 10

volumes:
  database_data:
"#
        )),
        DbKind::Mysql => Some(format!(
            r#"services:
  database:
    image: mysql:8.4
    environment:
      MYSQL_ROOT_PASSWORD: root
      MYSQL_DATABASE: {db_name}
    ports:
      - "${{MYSQL_PORT:-3306}}:3306"
    volumes:
      - database_data:/var/lib/mysql
    healthcheck:
      test: ["CMD", "mysqladmin", "ping", "-h", "127.0.0.1", "-uroot", "-proot"]
      interval: 5s
      timeout: 5s
      retries: 15

volumes:
  database_data:
"#
        )),
    }
}

fn render_initial_migration(table_name: &str, db: DbKind) -> String {
    let id_col = match db {
        DbKind::Sqlite => "TEXT PRIMARY KEY",
        DbKind::Postgres => "UUID PRIMARY KEY",
        DbKind::Mysql => "BINARY(16) PRIMARY KEY",
    };
    format!(
        r"-- migrate:up
CREATE TABLE IF NOT EXISTS {table_name} (
    id {id_col},
    name TEXT NOT NULL,
    description TEXT
);

-- migrate:down
DROP TABLE IF EXISTS {table_name};
"
    )
}

fn render_readme(
    pkg_name: &str,
    starter: Option<&StarterResource>,
    port: u16,
    db: DbKind,
) -> String {
    let db_commands = match db {
        DbKind::Sqlite => "veyrheim migrations:migrate",
        DbKind::Postgres | DbKind::Mysql => {
            "docker compose up -d --wait\nveyrheim migrations:migrate"
        }
    };
    let db_section = format!(
        "\n## Database ({})\n\n```bash\n{db_commands}\n```\n",
        db.as_str()
    );

    let resource_section = match starter {
        Some(res) => format!(
            "## Starter Resource\n\nInspect `{}` in `src/` and run `cargo test` to exercise the full JSON-LD\npipeline via `veyrheim::test::TestClient`.\n",
            res.pascal
        ),
        None => "## Adding Your First Resource\n\nGenerate your first resource slice and run `cargo test`:\n\n```bash\nveyrheim make:resource Product\ncargo test\n```\n".to_owned(),
    };

    format!(
        r"# {pkg_name}

A JSON-LD / Hydra REST API powered by **Veyrheim**.

## Running locally

```bash
veyrheim serve
```

Or directly with Cargo:

```bash
cargo run
```

Useful CLI commands:

- `veyrheim route:list` — inspect all registered routes and operations
- `veyrheim about` — inspect application metadata, resources, and security configuration{db_section}

Endpoints:

- Hydra Entrypoint: `http://127.0.0.1:{port}/`
- Hydra API Documentation: `http://127.0.0.1:{port}/docs.jsonld`
- OpenAPI 3.1 JSON: `http://127.0.0.1:{port}/docs.json`
- Swagger UI: `http://127.0.0.1:{port}/docs`
- ReDoc: `http://127.0.0.1:{port}/redoc`
- Scalar: `http://127.0.0.1:{port}/scalar`

{resource_section}"
    )
}

fn render_lib_rs(pkg_name: &str, starter: Option<&StarterResource>) -> String {
    let mod_section = starter
        .map(|res| format!("\npub mod {};\n", res.snake))
        .unwrap_or_default();
    let sea_orm_imports = if starter.is_some() {
        "ConnectionTrait, DatabaseConnection, DbErr, Schema"
    } else {
        "DatabaseConnection, DbErr"
    };
    let resource_use = starter
        .map(|res| format!("\nuse crate::{}::{};\n", res.snake, res.pascal))
        .unwrap_or_default();
    let init_db_doc = if starter.is_some() {
        "/// Connects to `database_url` and creates tables if missing."
    } else {
        "/// Connects to `database_url` and configures the database connection."
    };
    let init_db_tail = match starter {
        Some(res) => format!(
            r"    let schema = Schema::new(db.get_database_backend());
    let mut stmt = schema.create_table_from_entity({}::entity::Entity);
    stmt.if_not_exists();
    db.execute(&stmt).await?;
",
            res.snake
        ),
        None => String::new(),
    };
    let resource_registration = starter
        .map(|res| format!("\n        .resource::<{}>()", res.pascal))
        .unwrap_or_default();

    format!(
        r#"//! `{pkg_name}` Veyrheim API application.
{mod_section}
use sea_orm::{{{sea_orm_imports}}};
use veyrheim::openapi::OpenApiInfo;
use veyrheim::{{App, BuildError, BuiltApp}};
{resource_use}
{init_db_doc}
pub async fn init_db(database_url: &str) -> Result<DatabaseConnection, DbErr> {{
    let db = veyrheim::orm::connect(database_url).await?;
{init_db_tail}    Ok(db)
}}

/// Builds the complete Veyrheim [`BuiltApp`] router.
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, BuildError> {{
    App::new()
        .openapi_info(OpenApiInfo::new("{pkg_name}", "0.1.0"))
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
        .state(db){resource_registration}
        .build()
}}
"#
    )
}

fn render_main_rs(crate_ident: &str, port: u16) -> String {
    format!(
        r#"//! Binary entry point for `{crate_ident}`.

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("{crate_ident}=info,tower_http=info,warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let addr = std::env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:{port}".to_owned());
    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set; configure it in `.env` or your environment")?;
    let db = {crate_ident}::init_db(&database_url).await?;
    let app = {crate_ident}::build_app(db)?;

    if app.handle_cli_hook().await? {{
        return Ok(());
    }}

    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("Listening on http://{{addr}} (docs: http://{{addr}}/docs)");
    axum::serve(listener, app.into_router()).await?;
    Ok(())
}}
"#
    )
}

fn render_test_db_setup(crate_ident: &str, db: DbKind) -> (String, String) {
    match db {
        DbKind::Sqlite => (
            format!(
                r#"    let db_path = std::env::temp_dir().join(format!(
        "{crate_ident}_api_test_{{}}.sqlite",
        uuid::Uuid::now_v7()
    ));
    let database_url = format!("sqlite://{{}}?mode=rwc", db_path.display());
    let db = {crate_ident}::init_db(&database_url)
        .await
        .expect("init sqlite");
    let app = {crate_ident}::build_app(db).expect("build app");"#
            ),
            r#"
    drop(client);
    let _ = std::fs::remove_file(&db_path);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db_path.display()));
    }"#
            .to_owned(),
        ),
        DbKind::Postgres | DbKind::Mysql => (
            format!(
                r#"    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();
    let database_url = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("TEST_DATABASE_URL or DATABASE_URL must be set in `.env` or environment");
    let db = {crate_ident}::init_db(&database_url)
        .await
        .expect("init database");
    let app = {crate_ident}::build_app(db).expect("build app");"#
            ),
            String::new(),
        ),
    }
}

fn render_integration_test(
    crate_ident: &str,
    starter: Option<&StarterResource>,
    db: DbKind,
) -> String {
    let (setup_lines, cleanup_lines) = render_test_db_setup(crate_ident, db);

    if let Some(res) = starter {
        let resource_pascal = &res.pascal;
        let resource_snake = &res.snake;
        let path = format!("/{}", pluralize(&to_kebab_case(resource_pascal)));
        format!(
            r#"//! End-to-end JSON-LD / Hydra API smoke tests.

use serde_json::json;
use veyrheim::test::TestClient;
use {crate_ident}::{resource_snake}::{resource_pascal};

#[tokio::test]
async fn crud_round_trip() {{
{setup_lines}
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
    client.get(&iri).await.assert_hydra_error(404);{cleanup_lines}
}}
"#
        )
    } else {
        format!(
            r#"//! End-to-end JSON-LD / Hydra API smoke tests.

use serde_json::json;
use veyrheim::test::TestClient;

#[tokio::test]
async fn entrypoint_and_docs_smoke() {{
{setup_lines}
    let client = TestClient::from_app(app);

    client
        .get("/")
        .await
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({{ "@type": "Entrypoint" }}));

    client
        .get("/docs.jsonld")
        .await
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({{ "@type": "hydra:ApiDocumentation" }}));

    client
        .get_with_headers("/docs.json", &[("accept", "application/json")])
        .await
        .assert_ok()
        .assert_json_contains(&json!({{ "openapi": "3.1.0" }}));{cleanup_lines}
}}
"#
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::Path;

    use crate::prompt::IoPrompter;

    use super::*;

    fn assert_all_rust_files_parse(files: &[GeneratedFile]) {
        for file in files {
            if file.relative_path.extension().and_then(|e| e.to_str()) == Some("rs") {
                syn::parse_file(&file.contents).unwrap_or_else(|e| {
                    panic!(
                        "generated `{}` must parse as valid Rust: {e}\n{}",
                        file.relative_path.display(),
                        file.contents
                    )
                });
            }
        }
    }

    #[test]
    fn db_kind_parsing_and_metadata() {
        assert_eq!(DbKind::default(), DbKind::Sqlite);
        assert_eq!(DbKind::parse("sqlite").unwrap(), DbKind::Sqlite);
        assert_eq!(DbKind::parse("sqlite3").unwrap(), DbKind::Sqlite);
        assert_eq!(DbKind::parse("postgres").unwrap(), DbKind::Postgres);
        assert_eq!(DbKind::parse("postgresql").unwrap(), DbKind::Postgres);
        assert_eq!(DbKind::parse("pg").unwrap(), DbKind::Postgres);
        assert_eq!(DbKind::parse("mysql").unwrap(), DbKind::Mysql);
        assert_eq!(DbKind::parse("mariadb").unwrap(), DbKind::Mysql);

        for invalid in ["none", "memory", "in-memory", "oracle"] {
            let err = DbKind::parse(invalid).unwrap_err();
            assert!(
                err.to_string()
                    .contains("expected `sqlite`, `postgres`, or `mysql`"),
                "unexpected error for `{invalid}`: {err}"
            );
        }

        assert_eq!(DbKind::Sqlite.sea_orm_driver_feature(), "sqlx-sqlite");
        assert_eq!(DbKind::Postgres.sea_orm_driver_feature(), "sqlx-postgres");
        assert_eq!(DbKind::Mysql.sea_orm_driver_feature(), "sqlx-mysql");
        assert_eq!(
            DbKind::Sqlite.default_database_url("my-api"),
            "sqlite://my_api.sqlite?mode=rwc"
        );
        assert!(
            DbKind::Postgres
                .default_database_url("my-api")
                .starts_with("postgres://")
        );
        assert!(
            DbKind::Mysql
                .default_database_url("my-api")
                .starts_with("mysql://")
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn generates_multi_db_templates_with_env_migration_and_cli_hook() {
        for (db, driver, expected_pk) in [
            (DbKind::Sqlite, "sqlx-sqlite", "TEXT PRIMARY KEY"),
            (DbKind::Postgres, "sqlx-postgres", "UUID PRIMARY KEY"),
            (DbKind::Mysql, "sqlx-mysql", "BINARY(16) PRIMARY KEY"),
        ] {
            let empty_spec = ProjectScaffoldSpec {
                name: "demo-api".to_owned(),
                destination: PathBuf::from("demo-api"),
                resource: None,
                db,
                port: 8080,
                veyrheim_path: None,
                force: false,
            };
            let empty_files = generate_project_files_for_spec(&empty_spec).unwrap();
            assert_all_rust_files_parse(&empty_files);

            assert!(
                empty_files
                    .iter()
                    .any(|f| f.relative_path == Path::new("migrations/.gitkeep"))
            );
            assert!(
                empty_files
                    .iter()
                    .any(|f| f.relative_path == Path::new("seeds/.gitkeep"))
            );
            assert!(
                !empty_files
                    .iter()
                    .any(|f| f.relative_path.starts_with("src/item"))
            );
            assert!(
                !empty_files
                    .iter()
                    .any(|f| f.relative_path.to_string_lossy().contains("0001_create_"))
            );

            let empty_lib = &empty_files
                .iter()
                .find(|f| f.relative_path == Path::new("src/lib.rs"))
                .unwrap()
                .contents;
            assert!(empty_lib.contains("veyrheim::orm::connect(database_url)"));
            assert!(!empty_lib.contains("Schema"));
            assert!(!empty_lib.contains(".resource::<"));

            let empty_test = &empty_files
                .iter()
                .find(|f| f.relative_path == Path::new("tests/api_test.rs"))
                .unwrap()
                .contents;
            assert!(empty_test.contains("\"@type\": \"Entrypoint\""));
            assert!(empty_test.contains("\"@type\": \"hydra:ApiDocumentation\""));
            assert!(empty_test.contains("\"openapi\": \"3.1.0\""));
            assert!(!empty_test.contains("sqlite::memory:"));

            let empty_readme = &empty_files
                .iter()
                .find(|f| f.relative_path == Path::new("README.md"))
                .unwrap()
                .contents;
            assert!(empty_readme.contains("veyrheim make:resource Product"));
            if db == DbKind::Sqlite {
                assert!(!empty_readme.contains("docker compose up -d --wait"));
            } else {
                assert!(empty_readme.contains("docker compose up -d --wait"));
            }

            let compose = empty_files
                .iter()
                .find(|f| f.relative_path == Path::new("compose.yaml"));
            match db {
                DbKind::Sqlite => assert!(compose.is_none()),
                DbKind::Postgres => {
                    let yaml = &compose.expect("postgres compose.yaml").contents;
                    assert!(yaml.contains("image: postgres:17"));
                    assert!(yaml.contains("POSTGRES_USER: postgres"));
                    assert!(yaml.contains("POSTGRES_PASSWORD: postgres"));
                    assert!(yaml.contains("POSTGRES_DB: demo_api"));
                    assert!(yaml.contains("pg_isready -U postgres -d demo_api"));
                }
                DbKind::Mysql => {
                    let yaml = &compose.expect("mysql compose.yaml").contents;
                    assert!(yaml.contains("image: mysql:8.4"));
                    assert!(yaml.contains("MYSQL_ROOT_PASSWORD: root"));
                    assert!(yaml.contains("MYSQL_DATABASE: demo_api"));
                    assert!(yaml.contains("mysqladmin"));
                }
            }

            let spec = ProjectScaffoldSpec {
                name: "demo-api".to_owned(),
                destination: PathBuf::from("demo-api"),
                resource: Some("Article".to_owned()),
                db,
                port: 8080,
                veyrheim_path: None,
                force: false,
            };
            let files = generate_project_files_for_spec(&spec).unwrap();
            assert_all_rust_files_parse(&files);

            let cargo = &files
                .iter()
                .find(|f| f.relative_path == Path::new("Cargo.toml"))
                .unwrap()
                .contents;
            assert!(cargo.contains("edition = \"2024\""));
            assert!(cargo.contains("rust-version = \"1.94\""));
            assert!(cargo.contains("dotenvy = \"0.15\""));
            assert!(cargo.contains(driver));
            assert!(cargo.contains("with-chrono"));
            assert!(cargo.contains("with-rust_decimal"));
            assert!(cargo.contains("with-uuid"));
            assert!(cargo.contains("\"orm\""));

            let main_rs = &files
                .iter()
                .find(|f| f.relative_path == Path::new("src/main.rs"))
                .unwrap()
                .contents;
            assert!(main_rs.contains("dotenvy::from_filename(\".env.local\")"));
            assert!(main_rs.contains("dotenvy::dotenv()"));
            assert!(main_rs.contains("if app.handle_cli_hook().await?"));

            let lib_rs = &files
                .iter()
                .find(|f| f.relative_path == Path::new("src/lib.rs"))
                .unwrap()
                .contents;
            assert!(lib_rs.contains("veyrheim::orm::connect(database_url)"));
            assert!(lib_rs.contains("pub mod article;"));
            assert!(lib_rs.contains(".resource::<Article>()"));

            let env_example = &files
                .iter()
                .find(|f| f.relative_path == Path::new(".env.example"))
                .unwrap()
                .contents;
            assert!(env_example.contains("BIND_ADDR=127.0.0.1:8080"));
            assert!(env_example.contains("DATABASE_URL="));

            let migration = &files
                .iter()
                .find(|f| f.relative_path == Path::new("migrations/0001_create_articles.sql"))
                .unwrap()
                .contents;
            assert!(migration.contains(expected_pk));

            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/article/mod.rs"))
            );

            let api_test = &files
                .iter()
                .find(|f| f.relative_path == Path::new("tests/api_test.rs"))
                .unwrap()
                .contents;
            assert!(!api_test.contains("sqlite::memory:"));
            if db == DbKind::Sqlite {
                assert!(api_test.contains("temp_dir()"));
                assert!(api_test.contains("?mode=rwc"));
            } else {
                assert!(api_test.contains("TEST_DATABASE_URL"));
                assert!(api_test.contains("dotenvy::dotenv()"));
            }

            let with_res_compose = files
                .iter()
                .find(|f| f.relative_path == Path::new("compose.yaml"));
            assert_eq!(with_res_compose.is_some(), db != DbKind::Sqlite);
        }
    }

    #[test]
    fn interactive_new_project_prompter() {
        let input = Cursor::new("shop-api\n2\n4000\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        let spec =
            resolve_new_project_interactive(&mut prompter, None, None, None, None, None, false)
                .unwrap();

        assert_eq!(spec.name, "shop-api");
        assert!(spec.resource.is_none());
        assert_eq!(spec.db, DbKind::Postgres);
        assert_eq!(spec.port, 4000);

        let rendered_prompts = String::from_utf8(output).unwrap();
        assert!(!rendered_prompts.contains("Starter resource"));
    }
}

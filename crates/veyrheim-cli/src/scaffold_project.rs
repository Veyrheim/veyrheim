//! Scaffolding generator for `veyrheim new`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::prompt::Prompter;
use crate::scaffold_resource::{
    FieldSpec, GeneratedFile, IdType, MakeResourceOptions, OperationKind, generate_resource_files,
    write_generated_files,
};

/// Database backend template for `veyrheim new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DbKind {
    /// In-memory store with no ORM dependency.
    #[default]
    None,
    /// SQLite via `sea-orm` (`sqlx-sqlite`).
    Sqlite,
    /// PostgreSQL via `sea-orm` (`sqlx-postgres`).
    Postgres,
    /// MySQL / MariaDB via `sea-orm` (`sqlx-mysql`).
    Mysql,
}

impl DbKind {
    /// Parses a CLI database backend flag (`none`, `sqlite`, `postgres`, or `mysql`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not a supported database backend.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "memory" | "in-memory" => Ok(Self::None),
            "sqlite" | "sqlite3" => Ok(Self::Sqlite),
            "postgres" | "postgresql" | "pg" => Ok(Self::Postgres),
            "mysql" | "mariadb" => Ok(Self::Mysql),
            other => bail!(
                "unsupported database backend `{other}`; expected `none`, `sqlite`, `postgres`, or `mysql`"
            ),
        }
    }

    /// Returns the canonical lowercase name of this backend.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }

    /// Returns `true` when this backend enables `SeaORM`.
    pub const fn is_orm(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Returns the default `DATABASE_URL` for local development, or `None` for [`DbKind::None`].
    pub fn default_database_url(self, pkg_name: &str) -> Option<String> {
        let db_name = to_snake_case(pkg_name);
        match self {
            Self::None => None,
            Self::Sqlite => Some(format!("sqlite://{db_name}.sqlite?mode=rwc")),
            Self::Postgres => Some(format!(
                "postgres://postgres:postgres@127.0.0.1:5432/{db_name}"
            )),
            Self::Mysql => Some(format!("mysql://root:root@127.0.0.1:3306/{db_name}")),
        }
    }

    /// Returns the `sea-orm` `SQLx` driver Cargo feature for this backend.
    pub const fn sea_orm_driver_feature(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Sqlite => Some("sqlx-sqlite"),
            Self::Postgres => Some("sqlx-postgres"),
            Self::Mysql => Some("sqlx-mysql"),
        }
    }
}

/// Configuration for `veyrheim new` (backwards-compatible struct).
#[derive(Debug, Clone)]
pub struct NewProjectOptions {
    /// Cargo package name (e.g. `my-api`).
    pub name: String,
    /// Directory where the project folder will be created.
    pub destination: PathBuf,
    /// Starter resource name (defaults to `Item`).
    pub resource: String,
    /// Include ORM dependencies and SQLite bootstrap boilerplate.
    pub orm: bool,
    /// Default HTTP listening port in `src/main.rs`.
    pub port: u16,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Full multi-database specification for `veyrheim new`.
#[derive(Debug, Clone)]
pub struct ProjectScaffoldSpec {
    /// Cargo package name (e.g. `my-api`).
    pub name: String,
    /// Directory where the project folder will be created.
    pub destination: PathBuf,
    /// Starter resource name (defaults to `Item`).
    pub resource: String,
    /// Database backend (`none`, `sqlite`, `postgres`, or `mysql`).
    pub db: DbKind,
    /// Default HTTP listening port in `src/main.rs`.
    pub port: u16,
    /// Overwrite existing files if present.
    pub force: bool,
}

impl From<&NewProjectOptions> for ProjectScaffoldSpec {
    fn from(opts: &NewProjectOptions) -> Self {
        Self {
            name: opts.name.clone(),
            destination: opts.destination.clone(),
            resource: opts.resource.clone(),
            db: if opts.orm {
                DbKind::Sqlite
            } else {
                DbKind::None
            },
            port: opts.port,
            force: opts.force,
        }
    }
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
    orm_flag: bool,
    port: Option<u16>,
    force: bool,
) -> Result<ProjectScaffoldSpec> {
    let resolved_name = match name {
        Some(n) => n,
        None => prompter.text("Project name (kebab-case, e.g. my-api)", None)?,
    };
    let resolved_destination = destination.unwrap_or_else(|| PathBuf::from(&resolved_name));

    let resolved_resource = match resource {
        Some(r) => r,
        None if prompter.is_interactive() => {
            prompter.text("Starter resource name", Some("Item"))?
        }
        None => "Item".to_owned(),
    };

    let resolved_db = match db {
        Some(raw) => DbKind::parse(&raw)?,
        None if orm_flag => DbKind::Sqlite,
        None if prompter.is_interactive() => {
            let idx = prompter.select(
                "Database backend",
                &["none (in-memory)", "sqlite", "postgres", "mysql"],
                0,
            )?;
            match idx {
                1 => DbKind::Sqlite,
                2 => DbKind::Postgres,
                3 => DbKind::Mysql,
                _ => DbKind::None,
            }
        }
        None => DbKind::None,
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
        force,
    })
}

/// Renders all files for a new Veyrheim project without touching disk.
///
/// # Errors
///
/// Returns an error if the package name or starter resource name is invalid.
pub fn generate_project_files(opts: &NewProjectOptions) -> Result<Vec<GeneratedFile>> {
    generate_project_files_for_spec(&opts.into())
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

    let resource_pascal = to_pascal_case(&spec.resource);
    let resource_snake = to_snake_case(&resource_pascal);
    let plural_snake = pluralize(&resource_snake);
    let orm = spec.db.is_orm();

    let env_contents = render_env_file(&pkg_name, &crate_ident, spec.port, spec.db);

    let mut files = vec![
        GeneratedFile {
            relative_path: PathBuf::from("Cargo.toml"),
            contents: render_cargo_toml(&pkg_name, spec.db),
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
            contents: render_readme(&pkg_name, &resource_pascal, spec.port, spec.db),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/lib.rs"),
            contents: render_lib_rs(&pkg_name, &resource_pascal, &resource_snake, orm),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/main.rs"),
            contents: render_main_rs(&crate_ident, &pkg_name, spec.port, spec.db),
        },
        GeneratedFile {
            relative_path: PathBuf::from("tests/api_test.rs"),
            contents: render_integration_test(&crate_ident, &resource_pascal, orm),
        },
    ];

    if orm {
        files.push(GeneratedFile {
            relative_path: PathBuf::from(format!("migrations/0001_create_{plural_snake}.sql")),
            contents: render_initial_migration(&plural_snake, spec.db),
        });
        files.push(GeneratedFile {
            relative_path: PathBuf::from("seeds/.gitkeep"),
            contents: String::new(),
        });
    }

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
        orm,
        force: spec.force,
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
    create_project_for_spec(&opts.into())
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

fn render_cargo_toml(pkg_name: &str, db: DbKind) -> String {
    let orm = db.is_orm();
    let veyrheim_features = if orm {
        r#"["openapi", "swagger-ui", "redoc", "scalar", "orm"]"#
    } else {
        r#"["openapi", "swagger-ui", "redoc", "scalar"]"#
    };
    let orm_dep = db.sea_orm_driver_feature().map_or_else(String::new, |driver| {
        format!(
            "sea-orm = {{ version = \"2.0\", features = [\"{driver}\", \"runtime-tokio-rustls\", \"macros\", \"with-uuid\"] }}\n"
        )
    });
    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.94"

[dependencies]
axum = "0.8"
garde = {{ version = "0.23", features = ["derive"] }}
{orm_dep}serde = {{ version = "1", features = ["derive"] }}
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

fn render_env_file(pkg_name: &str, crate_ident: &str, port: u16, db: DbKind) -> String {
    let mut s =
        format!("BIND_ADDR=127.0.0.1:{port}\nRUST_LOG={crate_ident}=info,tower_http=info,warn\n");
    if let Some(url) = db.default_database_url(pkg_name) {
        let _ = writeln!(s, "DATABASE_URL={url}");
    }
    s
}

fn render_initial_migration(table_name: &str, db: DbKind) -> String {
    let id_col = match db {
        DbKind::Postgres => "UUID PRIMARY KEY",
        DbKind::Mysql => "CHAR(36) PRIMARY KEY",
        DbKind::Sqlite | DbKind::None => "TEXT PRIMARY KEY",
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

fn render_readme(pkg_name: &str, resource_pascal: &str, port: u16, db: DbKind) -> String {
    let db_section = if db.is_orm() {
        format!(
            "\n## Database ({})\n\n```bash\nveyrheim migrations:migrate\n```\n",
            db.as_str()
        )
    } else {
        String::new()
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

## Starter Resource

Inspect `{resource_pascal}` in `src/` and run `cargo test` to exercise the full JSON-LD
pipeline via `veyrheim-test`.
"
    )
}

fn render_lib_rs(pkg_name: &str, resource_pascal: &str, resource_snake: &str, orm: bool) -> String {
    if orm {
        format!(
            r#"//! `{pkg_name}` Veyrheim API application.

pub mod {resource_snake};

use sea_orm::{{ConnectionTrait, Database, DatabaseConnection, DbErr, Schema}};
use veyrheim::openapi::OpenApiInfo;
use veyrheim::{{App, BuildError, BuiltApp}};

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
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, BuildError> {{
    App::new()
        .openapi_info(OpenApiInfo::new("{pkg_name}", "0.1.0"))
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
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

use veyrheim::openapi::OpenApiInfo;
use veyrheim::{{App, BuildError, BuiltApp}};

use crate::{resource_snake}::store::{resource_pascal}Store;
use crate::{resource_snake}::{resource_pascal};

/// Builds the complete Veyrheim [`BuiltApp`] router.
pub fn build_app() -> Result<BuiltApp, BuildError> {{
    App::new()
        .openapi_info(OpenApiInfo::new("{pkg_name}", "0.1.0"))
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
        .state({resource_pascal}Store::default())
        .resource::<{resource_pascal}>()
        .build()
}}
"#
        )
    }
}

fn render_main_rs(crate_ident: &str, pkg_name: &str, port: u16, db: DbKind) -> String {
    let app_init = if let Some(default_url) = db.default_database_url(pkg_name) {
        format!(
            r#"    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "{default_url}".to_owned());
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

fn render_integration_test(crate_ident: &str, resource_pascal: &str, orm: bool) -> String {
    let resource_snake = to_snake_case(resource_pascal);
    let path = format!("/{}", pluralize(&to_kebab_case(resource_pascal)));
    let build_line = if orm {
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

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::Path;

    use crate::prompt::IoPrompter;

    use super::*;

    #[test]
    fn db_kind_parsing_and_metadata() {
        assert_eq!(DbKind::parse("none").unwrap(), DbKind::None);
        assert_eq!(DbKind::parse("sqlite").unwrap(), DbKind::Sqlite);
        assert_eq!(DbKind::parse("postgres").unwrap(), DbKind::Postgres);
        assert_eq!(DbKind::parse("mysql").unwrap(), DbKind::Mysql);
        assert!(DbKind::parse("oracle").is_err());

        assert!(!DbKind::None.is_orm());
        assert!(DbKind::Sqlite.is_orm());
        assert_eq!(DbKind::Sqlite.sea_orm_driver_feature(), Some("sqlx-sqlite"));
        assert_eq!(
            DbKind::Postgres.sea_orm_driver_feature(),
            Some("sqlx-postgres")
        );
        assert_eq!(DbKind::Mysql.sea_orm_driver_feature(), Some("sqlx-mysql"));
        assert!(DbKind::None.default_database_url("my-api").is_none());
        assert!(
            DbKind::Postgres
                .default_database_url("my-api")
                .unwrap()
                .starts_with("postgres://")
        );
    }

    #[test]
    fn generates_multi_db_templates_with_env_migration_and_cli_hook() {
        for (db, driver) in [
            (DbKind::None, None),
            (DbKind::Sqlite, Some("sqlx-sqlite")),
            (DbKind::Postgres, Some("sqlx-postgres")),
            (DbKind::Mysql, Some("sqlx-mysql")),
        ] {
            let spec = ProjectScaffoldSpec {
                name: "demo-api".to_owned(),
                destination: PathBuf::from("demo-api"),
                resource: "Article".to_owned(),
                db,
                port: 8080,
                force: false,
            };
            let files = generate_project_files_for_spec(&spec).unwrap();

            let cargo = &files
                .iter()
                .find(|f| f.relative_path == Path::new("Cargo.toml"))
                .unwrap()
                .contents;
            assert!(cargo.contains("edition = \"2024\""));
            assert!(cargo.contains("rust-version = \"1.94\""));
            if let Some(drv) = driver {
                assert!(cargo.contains(drv));
            } else {
                assert!(!cargo.contains("sea-orm"));
            }

            let main_rs = &files
                .iter()
                .find(|f| f.relative_path == Path::new("src/main.rs"))
                .unwrap()
                .contents;
            assert!(main_rs.contains("if app.handle_cli_hook().await?"));

            let env_example = &files
                .iter()
                .find(|f| f.relative_path == Path::new(".env.example"))
                .unwrap()
                .contents;
            assert!(env_example.contains("BIND_ADDR=127.0.0.1:8080"));
            assert_eq!(env_example.contains("DATABASE_URL="), db.is_orm());

            let has_migration = files
                .iter()
                .any(|f| f.relative_path == Path::new("migrations/0001_create_articles.sql"));
            assert_eq!(has_migration, db.is_orm());
        }
    }

    #[test]
    fn interactive_new_project_prompter() {
        let input = Cursor::new("shop-api\nProduct\n3\n4000\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        let spec = resolve_new_project_interactive(
            &mut prompter,
            None,
            None,
            None,
            None,
            false,
            None,
            false,
        )
        .unwrap();

        assert_eq!(spec.name, "shop-api");
        assert_eq!(spec.resource, "Product");
        assert_eq!(spec.db, DbKind::Postgres);
        assert_eq!(spec.port, 4000);
    }
}

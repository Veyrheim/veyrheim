//! Scaffolding generator for `veyrheim new`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_kebab_case, to_pascal_case, to_snake_case};
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{GeneratedFile, write_generated_files};
use crate::scaffold_starter::{
    StarterResource, generate_config_files, generate_starter_crud_slice,
    generate_starter_services_and_enum, primary_docs_ui,
};

/// OpenAPI documentation UI options for `veyrheim new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocsUi {
    /// Interactive Swagger UI served at `/docs`.
    Swagger,
    /// Modern Scalar API reference served at `/scalar`.
    Scalar,
    /// Three-panel ReDoc reference served at `/redoc`.
    Redoc,
}

impl DocsUi {
    /// All supported documentation UIs in canonical order.
    pub const ALL: [Self; 3] = [Self::Swagger, Self::Scalar, Self::Redoc];

    /// Default documentation UI selection (Swagger UI + Scalar).
    pub const DEFAULT: [Self; 2] = [Self::Swagger, Self::Scalar];

    /// Parses a comma-separated list of documentation UIs (`swagger`, `scalar`, `redoc`, `all`,
    /// or `none`).
    ///
    /// # Errors
    ///
    /// Returns an error if the input is empty, contains an unknown token, or mixes `none` with
    /// UI tokens.
    pub fn parse_csv(csv: &str) -> Result<Vec<Self>> {
        let tokens: Vec<String> = csv
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.is_empty() {
            bail!(
                "expected at least one documentation UI (`swagger`, `scalar`, `redoc`, `all`, or `none`)"
            );
        }
        let mut has_none = false;
        let mut selected = Vec::new();
        for token in &tokens {
            match token.as_str() {
                "none" => has_none = true,
                "all" => {
                    for ui in Self::ALL {
                        if !selected.contains(&ui) {
                            selected.push(ui);
                        }
                    }
                }
                "swagger" | "swagger-ui" => {
                    if !selected.contains(&Self::Swagger) {
                        selected.push(Self::Swagger);
                    }
                }
                "scalar" => {
                    if !selected.contains(&Self::Scalar) {
                        selected.push(Self::Scalar);
                    }
                }
                "redoc" => {
                    if !selected.contains(&Self::Redoc) {
                        selected.push(Self::Redoc);
                    }
                }
                other => bail!(
                    "unknown documentation UI `{other}`; expected `swagger`, `scalar`, `redoc`, `all`, or `none`"
                ),
            }
        }
        if has_none && !selected.is_empty() {
            bail!("cannot combine `none` with other documentation UIs");
        }
        if has_none {
            return Ok(Vec::new());
        }
        let ordered: Vec<Self> = Self::ALL
            .into_iter()
            .filter(|ui| selected.contains(ui))
            .collect();
        Ok(ordered)
    }

    /// Returns the canonical lowercase CLI name of this documentation UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Swagger => "swagger",
            Self::Scalar => "scalar",
            Self::Redoc => "redoc",
        }
    }

    /// Returns the `veyrheim` Cargo feature name enabling this documentation UI.
    #[must_use]
    pub const fn cargo_feature(self) -> &'static str {
        match self {
            Self::Swagger => "swagger-ui",
            Self::Scalar => "scalar",
            Self::Redoc => "redoc",
        }
    }

    /// Returns the human-readable display name of this documentation UI.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Swagger => "Swagger UI",
            Self::Scalar => "Scalar",
            Self::Redoc => "ReDoc",
        }
    }

    /// Returns the HTTP route path where this documentation UI is mounted.
    #[must_use]
    pub const fn route_path(self) -> &'static str {
        match self {
            Self::Swagger => "/docs",
            Self::Scalar => "/scalar",
            Self::Redoc => "/redoc",
        }
    }
}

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
    /// Optional starter resource name (defaults to `Item` unless `minimal` is `true`).
    pub resource: Option<String>,
    /// When `true`, scaffolds a minimal empty project without starter resources or services.
    pub minimal: bool,
    /// Database backend (`sqlite`, `postgres`, or `mysql`).
    pub db: DbKind,
    /// Default HTTP listening port in `config/veyrheim.toml`.
    pub port: u16,
    /// OpenAPI documentation UIs to include (defaults to Swagger UI + Scalar).
    pub docs: Vec<DocsUi>,
    /// Optional local path to a `veyrheim/crates` directory (for unreleased local testing).
    pub veyrheim_path: Option<PathBuf>,
    /// Overwrite existing files if present.
    pub force: bool,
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
    minimal: bool,
    db: Option<String>,
    port: Option<u16>,
    docs: Option<String>,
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
        Some(0) => bail!("invalid port `0` (expected 1..=65535)"),
        Some(p) => p,
        None if prompter.is_interactive() => {
            let validator = |raw: &str| match raw.trim().parse::<u16>() {
                Ok(p) if p > 0 => Ok(()),
                _ => Err(format!("invalid port `{raw}` (expected 1..=65535)")),
            };
            let raw = prompter.text_with_options(
                TextPrompt::new("Default HTTP port")
                    .default("3000")
                    .validator(&validator),
            )?;
            raw.trim()
                .parse::<u16>()
                .map_err(|_| anyhow::anyhow!("invalid port `{raw}` (expected 1..=65535)"))?
        }
        None => 3000,
    };

    let resolved_docs = match docs {
        Some(raw) => DocsUi::parse_csv(&raw)?,
        None if prompter.is_interactive() => {
            let choices = ["swagger", "scalar", "redoc"];
            let selected = prompter.multi_select("Documentation UIs", &choices, &[0, 1])?;
            DocsUi::ALL
                .into_iter()
                .enumerate()
                .filter_map(|(idx, ui)| selected.contains(&idx).then_some(ui))
                .collect()
        }
        None => DocsUi::DEFAULT.to_vec(),
    };

    Ok(ProjectScaffoldSpec {
        name: resolved_name,
        destination: resolved_destination,
        resource: resolved_resource,
        minimal,
        db: resolved_db,
        port: resolved_port,
        docs: resolved_docs,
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

    let starter = if spec.minimal {
        None
    } else {
        let raw_resource = spec.resource.as_deref().unwrap_or("Item");
        let pascal = to_pascal_case(raw_resource);
        if pascal.is_empty() || !is_valid_rust_ident(&pascal) {
            bail!("invalid starter resource name `{raw_resource}`");
        }
        Some(StarterResource::new(pascal))
    };

    let env_contents = render_env_file(&pkg_name, &crate_ident, spec.port, spec.db);

    let mut files = vec![
        GeneratedFile {
            relative_path: PathBuf::from("Cargo.toml"),
            contents: render_cargo_toml(
                &pkg_name,
                spec.db,
                &spec.docs,
                spec.veyrheim_path.as_deref(),
            ),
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
            relative_path: PathBuf::from("build.rs"),
            contents: "fn main() {\n    println!(\"cargo:rerun-if-changed=src\");\n}\n".to_owned(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("README.md"),
            contents: render_readme(&pkg_name, starter.as_ref(), spec.port, spec.db, &spec.docs),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/lib.rs"),
            contents: render_lib_rs(&pkg_name, starter.as_ref()),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/main.rs"),
            contents: render_main_rs(&crate_ident, &spec.docs),
        },
        GeneratedFile {
            relative_path: PathBuf::from("tests/api_test.rs"),
            contents: render_integration_test(&crate_ident, starter.as_ref(), spec.db, &spec.docs),
        },
        GeneratedFile {
            relative_path: PathBuf::from("seeds/.gitkeep"),
            contents: String::new(),
        },
    ];

    files.extend(generate_config_files(
        &pkg_name,
        spec.port,
        &spec.docs,
        starter.as_ref(),
    ));

    if let Some(compose_contents) = render_compose_yaml(&pkg_name, spec.db) {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("compose.yaml"),
            contents: compose_contents,
        });
    }

    if let Some(starter) = starter {
        files.extend(generate_starter_services_and_enum());
        files.extend(generate_starter_crud_slice(&starter, spec.db));
    } else {
        files.push(GeneratedFile {
            relative_path: PathBuf::from("migrations/.gitkeep"),
            contents: String::new(),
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
    docs: &[DocsUi],
    veyrheim_path: Option<&std::path::Path>,
) -> String {
    let driver = db.sea_orm_driver_feature();
    let mut features = vec!["\"openapi\"".to_owned()];
    for ui in DocsUi::ALL {
        if docs.contains(&ui) {
            features.push(format!("\"{}\"", ui.cargo_feature()));
        }
    }
    features.push("\"orm\"".to_owned());
    features.push("\"cache\"".to_owned());
    let features_list = features.join(", ");

    let (veyrheim_dep, veyrheim_test_dep) = if let Some(crates_dir) = veyrheim_path {
        let v_path = crates_dir.join("veyrheim");
        (
            format!(
                "veyrheim = {{ path = \"{}\", features = [{features_list}] }}",
                v_path.display()
            ),
            format!(
                "veyrheim = {{ path = \"{}\", features = [\"test-utils\"] }}",
                v_path.display()
            ),
        )
    } else {
        (
            format!("veyrheim = {{ version = \"0.8\", features = [{features_list}] }}"),
            "veyrheim = { version = \"0.8\", features = [\"test-utils\"] }".to_owned(),
        )
    };
    format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.94"

[dependencies]
chrono = {{ version = "0.4", features = ["serde"] }}
dotenvy = "0.15"
garde = {{ version = "0.23", features = ["derive", "email", "url", "rust_decimal"] }}
rust_decimal = {{ version = "1", features = ["serde"] }}
sea-orm = {{ version = "2.0", features = ["{driver}", "runtime-tokio-rustls", "macros", "with-chrono", "with-rust_decimal", "with-uuid"] }}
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

fn render_readme(
    pkg_name: &str,
    starter: Option<&StarterResource>,
    port: u16,
    db: DbKind,
    docs: &[DocsUi],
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

    let mut endpoints = format!(
        "- Hydra Entrypoint: `http://127.0.0.1:{port}/api`\n\
         - Hydra API Documentation: `http://127.0.0.1:{port}/api/docs.jsonld`\n\
         - OpenAPI 3.1 JSON: `http://127.0.0.1:{port}/api/docs.json`\n\
         - Health Check: `http://127.0.0.1:{port}/health`"
    );
    for ui in DocsUi::ALL {
        if docs.contains(&ui) {
            let _ = write!(
                endpoints,
                "\n- {}: `http://127.0.0.1:{port}/api{}`",
                ui.display_name(),
                ui.route_path()
            );
        }
    }

    let resource_section = match starter {
        Some(res) => format!(
            "## Starter Features\n\n\
            - `config/` — declarative TOML configuration (`veyrheim.toml`, `openapi.toml`, `api_description.md`)\n\
            - `src/{}/` — `{}` CRUD resource (`#[api_resource(..., orm)]`, `#[api_dto]`, `garde` validation, HTTP caching, and protected `POST {}/{{id}}/rename`)\n\
            - `src/status.rs` — zero-DB read-only enum resource (`/api/statuses`)\n\
            - `src/audit_hook.rs`, `src/authenticator.rs`, `src/access_voter.rs` — auto-discovered `#[hook]`, `#[authenticator]`, and `#[voter]` services\n\n\
            Run `cargo test` to exercise the full JSON-LD pipeline via `veyrheim::test::TestClient`.\n\n\
            ## Build Your API\n\n\
            - `veyrheim make:resource` — scaffold a new API resource slice\n\
            - `veyrheim make:authenticator` — add JWT, API key, or bearer authentication\n\
            - `veyrheim make:voter` — add fine-grained authorization rules\n\
            - `veyrheim make:hook` — add request lifecycle hooks\n\
            - `veyrheim list` — browse all CLI generators and database commands\n",
            res.snake,
            res.pascal,
            res.api_path()
        ),
        None => "## Build Your API\n\n\
            - `veyrheim make:resource` — scaffold a new API resource slice\n\
            - `veyrheim make:authenticator` — add JWT, API key, or bearer authentication\n\
            - `veyrheim make:voter` — add fine-grained authorization rules\n\
            - `veyrheim make:hook` — add request lifecycle hooks\n\
            - `veyrheim list` — browse all CLI generators and database commands\n"
            .to_owned(),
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

{endpoints}

{resource_section}"
    )
}

fn render_lib_rs(pkg_name: &str, starter: Option<&StarterResource>) -> String {
    let sea_orm_imports = if starter.is_some() {
        "ConnectionTrait, DatabaseConnection, DbErr, Schema"
    } else {
        "DatabaseConnection, DbErr"
    };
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

    format!(
        r"//! `{pkg_name}` Veyrheim API application.

veyrheim::discover_modules!();

use sea_orm::{{{sea_orm_imports}}};
use veyrheim::{{App, BuiltApp}};

{init_db_doc}
pub async fn init_db(database_url: &str) -> Result<DatabaseConnection, DbErr> {{
    let db = veyrheim::orm::connect(database_url).await?;
{init_db_tail}    Ok(db)
}}

/// Builds the complete Veyrheim [`BuiltApp`] from `config/` with full resource and service
/// auto-discovery.
pub fn build_app(db: DatabaseConnection) -> Result<BuiltApp, Box<dyn std::error::Error>> {{
    Ok(App::auto()?.state(db).build()?)
}}
"
    )
}

fn render_main_rs(crate_ident: &str, docs: &[DocsUi]) -> String {
    let docs_hint = if let Some(primary) = primary_docs_ui(docs) {
        format!("(docs: http://{{addr}}/api{})", primary.route_path())
    } else {
        "(openapi: http://{addr}/api/docs.json)".to_owned()
    };
    format!(
        r#"//! Binary entry point for `{crate_ident}`.

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {{
    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("{crate_ident}=info,tower_http=info,warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set; configure it in `.env` or your environment")?;
    let db = {crate_ident}::init_db(&database_url).await?;
    let app = {crate_ident}::build_app(db)?;
    let addr = app.bind_addr().to_owned();

    tracing::info!("Listening on http://{{addr}} {docs_hint}");
    app.serve().await?;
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

#[allow(clippy::too_many_lines)]
fn render_integration_test(
    crate_ident: &str,
    starter: Option<&StarterResource>,
    db: DbKind,
    docs: &[DocsUi],
) -> String {
    let (setup_lines, cleanup_lines) = render_test_db_setup(crate_ident, db);
    let redirect_check = primary_docs_ui(docs).map_or_else(String::new, |ui| {
        format!(
            r#"
    let root = client.get("/").await;
    assert_eq!(root.status(), 307);
    assert_eq!(root.header("location"), Some("/api{}"));
"#,
            ui.route_path()
        )
    });

    if let Some(res) = starter {
        let resource_pascal = &res.pascal;
        let resource_snake = &res.snake;
        let path = res.api_path();
        format!(
            r#"//! End-to-end JSON-LD / Hydra API smoke tests covering CRUD, validation, typed DTO
//! actions, auth/voters, enum resources, HTTP caching, OpenAPI 3.1, and `/health`.

use serde_json::json;
use veyrheim::test::TestClient;
use {crate_ident}::{resource_snake}::{resource_pascal};

#[tokio::test]
async fn starter_features_round_trip() {{
{setup_lines}
    let manifest = app.manifest();
    assert!(manifest.security.authenticator.is_some());
    assert_eq!(manifest.security.voters.len(), 1);
    assert_eq!(manifest.container.hooks.len(), 1);

    let client = TestClient::from_app(app);

    // Built-in /health, OpenAPI 3.1, and Hydra discovery
    client
        .get_with_headers("/health", &[("accept", "application/json")])
        .await
        .assert_ok()
        .assert_json_contains(&json!({{ "status": "ok" }}));
{redirect_check}
    client
        .get("/api")
        .await
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({{ "@type": "Entrypoint" }}));

    client
        .get_with_headers("/api/docs.json", &[("accept", "application/json")])
        .await
        .assert_ok()
        .assert_json_contains(&json!({{ "openapi": "3.1.0" }}));

    // Zero-DB enum resource with HTTP ETag caching
    let statuses = client.get("/api/statuses").await;
    statuses
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_hydra_collection(Some(3), 3);
    let etag = statuses.header("etag").expect("ETag header").to_owned();
    let not_modified = client
        .get_with_headers("/api/statuses", &[("if-none-match", &etag)])
        .await;
    assert_eq!(not_modified.status(), 304);

    // Validation failure returns 422 ConstraintViolation
    client
        .post("{path}", &json!({{ "name": "" }}))
        .await
        .assert_constraint_violation("name");

    // Full CRUD + protected custom typed DTO action
    let created = client
        .post("{path}", &json!({{ "name": "First {resource_pascal}", "description": "Starter item" }}))
        .await;
    created
        .assert_created()
        .assert_jsonld_content_type()
        .assert_matches_resource_schema::<{resource_pascal}>()
        .assert_json_contains(&json!({{ "name": "First {resource_pascal}" }}));

    let iri = created.json()["@id"].as_str().unwrap().to_owned();

    // Protected custom action enforces BearerAuthenticator + AccessVoter
    client
        .post(&format!("{{iri}}/rename"), &json!({{ "name": "Renamed" }}))
        .await
        .assert_hydra_error(401);
    client
        .with_bearer_token("regular-user")
        .post(&format!("{{iri}}/rename"), &json!({{ "name": "Renamed" }}))
        .await
        .assert_hydra_error(403);
    client
        .with_bearer_token("dev-admin")
        .post(&format!("{{iri}}/rename"), &json!({{ "name": "Renamed {resource_pascal}" }}))
        .await
        .assert_ok()
        .assert_json_contains(&json!({{
            "previous_name": "First {resource_pascal}",
            "name": "Renamed {resource_pascal}"
        }}));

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
        .get_with_headers("/health", &[("accept", "application/json")])
        .await
        .assert_ok()
        .assert_json_contains(&json!({{ "status": "ok" }}));
{redirect_check}
    client
        .get("/api")
        .await
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({{ "@type": "Entrypoint" }}));

    client
        .get("/api/docs.jsonld")
        .await
        .assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({{ "@type": "hydra:ApiDocumentation" }}));

    client
        .get_with_headers("/api/docs.json", &[("accept", "application/json")])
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
                minimal: true,
                db,
                port: 8080,
                docs: DocsUi::DEFAULT.to_vec(),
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
            assert!(empty_readme.contains("## Build Your API"));
            assert!(empty_readme.contains("veyrheim make:resource"));
            assert!(!empty_readme.contains("veyrheim make:resource Product"));
            assert!(empty_readme.contains("Swagger UI"));
            assert!(empty_readme.contains("Scalar"));
            assert!(!empty_readme.contains("ReDoc"));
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
                minimal: false,
                db,
                port: 8080,
                docs: DocsUi::DEFAULT.to_vec(),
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
            assert!(main_rs.contains("app.serve().await?"));

            let lib_rs = &files
                .iter()
                .find(|f| f.relative_path == Path::new("src/lib.rs"))
                .unwrap()
                .contents;
            assert!(lib_rs.contains("veyrheim::discover_modules!();"));
            assert!(lib_rs.contains("veyrheim::orm::connect(database_url)"));
            assert!(lib_rs.contains("App::auto()?.state(db).build()"));

            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("config/veyrheim.toml"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("config/openapi.toml"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("config/api_description.md"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("build.rs"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/audit_hook.rs"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/authenticator.rs"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/access_voter.rs"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/status.rs"))
            );
            assert!(
                files
                    .iter()
                    .any(|f| f.relative_path == Path::new("src/article/actions.rs"))
            );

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
    fn docs_ui_parsing_and_metadata() {
        assert_eq!(DocsUi::parse_csv("swagger").unwrap(), vec![DocsUi::Swagger]);
        assert_eq!(
            DocsUi::parse_csv("swagger-ui").unwrap(),
            vec![DocsUi::Swagger]
        );
        assert_eq!(
            DocsUi::parse_csv("redoc, scalar, redoc").unwrap(),
            vec![DocsUi::Scalar, DocsUi::Redoc]
        );
        assert_eq!(DocsUi::parse_csv("ALL").unwrap(), DocsUi::ALL.to_vec());
        assert_eq!(DocsUi::parse_csv("none").unwrap(), Vec::<DocsUi>::new());

        assert!(DocsUi::parse_csv("").is_err());
        assert!(DocsUi::parse_csv(" , ").is_err());
        assert!(DocsUi::parse_csv("rapidoc").is_err());
        assert!(DocsUi::parse_csv("none,swagger").is_err());

        assert_eq!(DocsUi::Swagger.as_str(), "swagger");
        assert_eq!(DocsUi::Scalar.as_str(), "scalar");
        assert_eq!(DocsUi::Redoc.as_str(), "redoc");
        assert_eq!(DocsUi::Swagger.cargo_feature(), "swagger-ui");
        assert_eq!(DocsUi::Scalar.cargo_feature(), "scalar");
        assert_eq!(DocsUi::Redoc.cargo_feature(), "redoc");
        assert_eq!(DocsUi::Swagger.display_name(), "Swagger UI");
        assert_eq!(DocsUi::Scalar.display_name(), "Scalar");
        assert_eq!(DocsUi::Redoc.display_name(), "ReDoc");
        assert_eq!(DocsUi::Swagger.route_path(), "/docs");
        assert_eq!(DocsUi::Scalar.route_path(), "/scalar");
        assert_eq!(DocsUi::Redoc.route_path(), "/redoc");
    }

    #[test]
    fn interactive_new_project_prompter() {
        let input = Cursor::new("shop-api\n2\n0\n4000\nscalar,redoc\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        let spec = resolve_new_project_interactive(
            &mut prompter,
            None,
            None,
            None,
            false,
            None,
            None,
            None,
            false,
        )
        .unwrap();

        assert_eq!(spec.name, "shop-api");
        assert!(spec.resource.is_none());
        assert!(!spec.minimal);
        assert_eq!(spec.db, DbKind::Postgres);
        assert_eq!(spec.port, 4000);
        assert_eq!(spec.docs, vec![DocsUi::Scalar, DocsUi::Redoc]);

        let rendered_prompts = String::from_utf8(output).unwrap();
        assert!(!rendered_prompts.contains("Starter resource"));
        assert!(rendered_prompts.contains("invalid port `0`"));
        assert!(rendered_prompts.contains("Documentation UIs"));

        let mut non_int = crate::prompt::NonInteractivePrompter;
        assert!(
            resolve_new_project_interactive(
                &mut non_int,
                Some("shop-api".to_owned()),
                None,
                None,
                false,
                None,
                Some(0),
                None,
                false,
            )
            .is_err()
        );
    }
}

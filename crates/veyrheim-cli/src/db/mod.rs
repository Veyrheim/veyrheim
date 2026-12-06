//! Database management (`db:*`), SQL-first migrations (`migrations:*`), and
//! `syn`-based `SeaORM` entity-to-SQL schema diffing and validation.

pub mod migrations;
pub mod schema_diff;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sea_orm::{
    ConnectionTrait, Database, DatabaseBackend, FromQueryResult, JsonValue, Statement,
    TransactionTrait,
};

use crate::console::Console;
use crate::output::{OutputFormat, Table};
use crate::theme::Theme;

/// Supported relational database backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbBackendKind {
    /// SQLite embedded database.
    Sqlite,
    /// PostgreSQL server.
    Postgres,
    /// MySQL or MariaDB server.
    Mysql,
}

impl DbBackendKind {
    /// Infers the database backend from a connection URL scheme.
    ///
    /// Recognizes `sqlite:`, `postgres://`, `postgresql://`, `mysql://`, and `mariadb://`.
    ///
    /// # Errors
    ///
    /// Returns an error if the URL scheme is missing or unsupported.
    pub fn from_url(url: &str) -> Result<Self> {
        let lower = url.trim().to_ascii_lowercase();
        if lower.starts_with("sqlite:") {
            Ok(Self::Sqlite)
        } else if lower.starts_with("postgres://") || lower.starts_with("postgresql://") {
            Ok(Self::Postgres)
        } else if lower.starts_with("mysql://") || lower.starts_with("mariadb://") {
            Ok(Self::Mysql)
        } else {
            bail!(
                "unsupported database URL scheme in `{}` (expected `sqlite:`, `postgres://`, `postgresql://`, `mysql://`, or `mariadb://`)",
                redact_database_url(url)
            );
        }
    }

    /// Converts this backend kind into the corresponding [`sea_orm::DatabaseBackend`].
    #[must_use]
    pub const fn to_sea_orm(self) -> DatabaseBackend {
        match self {
            Self::Sqlite => DatabaseBackend::Sqlite,
            Self::Postgres => DatabaseBackend::Postgres,
            Self::Mysql => DatabaseBackend::MySql,
        }
    }

    /// Returns a canonical lowercase name for this backend (`"sqlite"`, `"postgres"`, or `"mysql"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }
}

/// Parsed components of a database connection URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDatabaseUrl {
    /// Detected database backend.
    pub backend: DbBackendKind,
    /// Original trimmed connection URL.
    pub raw: String,
    /// Target database name (for PostgreSQL/MySQL) or SQLite filename.
    pub database_name: Option<String>,
    /// Maintenance URL pointing to `/postgres` (PostgreSQL) or `/` (MySQL) for `CREATE/DROP DATABASE`.
    pub maintenance_url: Option<String>,
    /// Local filesystem path for file-backed SQLite URLs (`None` for server DBs).
    pub sqlite_path: Option<PathBuf>,
}

/// Parses a database URL into its backend, target database name, maintenance URL, and SQLite path.
///
/// Supports:
/// - `sqlite://path/to/file.db?mode=rwc`
/// - `sqlite:path/to/file.db`
/// - `sqlite:///abs/path.db`
/// - `postgres://user:pass@host:5432/dbname?params`
/// - `postgresql://user:pass@host:5432/dbname?params`
/// - `mysql://user:pass@host:3306/dbname?params`
/// - `mariadb://user:pass@host:3306/dbname?params`
///
/// # Errors
///
/// Returns an error if the URL scheme is unsupported, malformed, or uses in-memory SQLite
/// (`:memory:`).
pub fn parse_database_url(url: &str) -> Result<ParsedDatabaseUrl> {
    let trimmed = url.trim();
    let backend = DbBackendKind::from_url(trimmed)?;

    match backend {
        DbBackendKind::Sqlite => parse_sqlite_url(trimmed),
        DbBackendKind::Postgres | DbBackendKind::Mysql => parse_server_url(trimmed, backend),
    }
}

fn parse_sqlite_url(raw: &str) -> Result<ParsedDatabaseUrl> {
    let after_scheme = raw.split_once(':').map_or("", |(_, rest)| rest);
    let (path_part, query_part) = after_scheme
        .split_once('?')
        .map_or((after_scheme, None), |(p, q)| (p, Some(q)));

    let is_memory_query = query_part.is_some_and(|query| {
        query
            .split('&')
            .any(|pair| pair.eq_ignore_ascii_case("mode=memory"))
    });
    if path_part.eq_ignore_ascii_case(":memory:")
        || path_part.eq_ignore_ascii_case("//:memory:")
        || is_memory_query
    {
        bail!(
            "in-memory SQLite (`:memory:`) is not supported; use a file-backed SQLite URL (e.g. `sqlite://app.sqlite?mode=rwc`), PostgreSQL, or MySQL"
        );
    }

    let file_str = if let Some(rest) = path_part.strip_prefix("///") {
        format!("/{rest}")
    } else if let Some(rest) = path_part.strip_prefix("//") {
        rest.to_owned()
    } else {
        path_part.to_owned()
    };

    if file_str.is_empty() {
        bail!("SQLite URL `{raw}` does not specify a database file path");
    }

    let sqlite_path = PathBuf::from(&file_str);
    let database_name = sqlite_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(ToOwned::to_owned)
        .or(Some(file_str));

    Ok(ParsedDatabaseUrl {
        backend: DbBackendKind::Sqlite,
        raw: raw.to_owned(),
        database_name,
        maintenance_url: None,
        sqlite_path: Some(sqlite_path),
    })
}

fn parse_server_url(raw: &str, backend: DbBackendKind) -> Result<ParsedDatabaseUrl> {
    let Some((scheme, rest)) = raw.split_once("://") else {
        bail!(
            "invalid database URL `{}`: missing `://`",
            redact_database_url(raw)
        );
    };

    let (without_query, query) = match rest.split_once('?') {
        Some((before, q)) => (before, Some(q)),
        None => (rest, None),
    };

    let (authority, db_name) = match without_query.split_once('/') {
        Some((auth, path)) => {
            let trimmed_path = path.trim_start_matches('/');
            let db = if trimmed_path.is_empty() {
                None
            } else {
                Some(trimmed_path.to_owned())
            };
            (auth, db)
        }
        None => (without_query, None),
    };

    if authority.is_empty() {
        bail!(
            "invalid database URL `{}`: missing host",
            redact_database_url(raw)
        );
    }

    let maint_path = match backend {
        DbBackendKind::Postgres => "/postgres",
        DbBackendKind::Mysql => "/",
        DbBackendKind::Sqlite => unreachable!(),
    };

    let maintenance_url = match query {
        Some(q) => format!("{scheme}://{authority}{maint_path}?{q}"),
        None => format!("{scheme}://{authority}{maint_path}"),
    };

    Ok(ParsedDatabaseUrl {
        backend,
        raw: raw.to_owned(),
        database_name: db_name,
        maintenance_url: Some(maintenance_url),
        sqlite_path: None,
    })
}

/// Masks the password segment in `scheme://user:PASSWORD@host/...` URLs for safe display.
#[must_use]
pub fn redact_database_url(url: &str) -> String {
    let trimmed = url.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return trimmed.to_owned();
    };
    let Some((userinfo, host_and_path)) = rest.split_once('@') else {
        return trimmed.to_owned();
    };
    let Some((user, _pass)) = userinfo.split_once(':') else {
        return trimmed.to_owned();
    };
    format!("{scheme}://{user}:***@{host_and_path}")
}

pub(crate) fn ensure_sqlite_rwc_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.contains("mode=") {
        return trimmed.to_owned();
    }
    if trimmed.contains('?') {
        format!("{trimmed}&mode=rwc")
    } else {
        format!("{trimmed}?mode=rwc")
    }
}

pub(crate) fn validate_sql_identifier(ident: &str) -> Result<()> {
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        bail!("SQL identifier cannot be empty");
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        bail!("invalid SQL identifier `{ident}`: must start with an ASCII letter or `_`");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        bail!(
            "invalid SQL identifier `{ident}`: only ASCII letters, digits, `_`, and `-` are allowed"
        );
    }
    Ok(())
}

pub(crate) fn quote_ident(ident: &str, backend: DbBackendKind) -> String {
    match backend {
        DbBackendKind::Mysql => format!("`{}`", ident.replace('`', "``")),
        DbBackendKind::Sqlite | DbBackendKind::Postgres => {
            format!("\"{}\"", ident.replace('"', "\"\""))
        }
    }
}

/// Creates the database referenced by `database_url`.
///
/// - **SQLite**: creates parent directories and initializes the SQLite file. Fails if the file
///   already exists and `!if_not_exists`.
/// - **PostgreSQL**: connects to the maintenance `/postgres` database and runs `CREATE DATABASE`.
/// - **MySQL**: connects to the server root URL and runs `CREATE DATABASE [IF NOT EXISTS]`.
///
/// # Errors
///
/// Returns an error if the URL is invalid, the database already exists when `!if_not_exists`,
/// or the database server rejects the creation statement.
pub async fn create_database(database_url: &str, if_not_exists: bool) -> Result<String> {
    let parsed = parse_database_url(database_url)?;

    match parsed.backend {
        DbBackendKind::Sqlite => {
            let path = parsed
                .sqlite_path
                .ok_or_else(|| anyhow::anyhow!("SQLite URL must specify a database file path"))?;
            if path.exists() {
                if if_not_exists {
                    return Ok(format!(
                        "SQLite database already exists at `{}`.",
                        path.display()
                    ));
                }
                bail!(
                    "SQLite database already exists at `{}` (pass `--if-not-exists` to ignore)",
                    path.display()
                );
            }
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create directory `{}`", parent.display())
                })?;
            }
            let connect_url = ensure_sqlite_rwc_url(&parsed.raw);
            let db = Database::connect(&connect_url).await.with_context(|| {
                format!("failed to create SQLite database at `{}`", path.display())
            })?;
            let _ = db.close().await;
            Ok(format!("Created SQLite database at `{}`.", path.display()))
        }
        DbBackendKind::Postgres => {
            let db_name = parsed.database_name.as_deref().ok_or_else(|| {
                anyhow::anyhow!("PostgreSQL URL must include a database name to create")
            })?;
            validate_sql_identifier(db_name)?;
            let maint_url = parsed
                .maintenance_url
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("missing PostgreSQL maintenance URL"))?;
            let db = Database::connect(maint_url).await.with_context(|| {
                format!(
                    "failed to connect to PostgreSQL maintenance database `{}`",
                    redact_database_url(maint_url)
                )
            })?;

            if if_not_exists {
                let exists_sql = format!(
                    "SELECT 1 FROM pg_database WHERE datname = '{}'",
                    db_name.replace('\'', "''")
                );
                let row = db
                    .query_one_raw(Statement::from_string(
                        DatabaseBackend::Postgres,
                        exists_sql,
                    ))
                    .await
                    .context("failed to check existing PostgreSQL databases")?;
                if row.is_some() {
                    let _ = db.close().await;
                    return Ok(format!("PostgreSQL database `{db_name}` already exists."));
                }
            }

            let quoted = quote_ident(db_name, DbBackendKind::Postgres);
            db.execute_unprepared(&format!("CREATE DATABASE {quoted}"))
                .await
                .with_context(|| format!("failed to create PostgreSQL database `{db_name}`"))?;
            let _ = db.close().await;
            Ok(format!("Created PostgreSQL database `{db_name}`."))
        }
        DbBackendKind::Mysql => {
            let db_name = parsed.database_name.as_deref().ok_or_else(|| {
                anyhow::anyhow!("MySQL URL must include a database name to create")
            })?;
            validate_sql_identifier(db_name)?;
            let maint_url = parsed
                .maintenance_url
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("missing MySQL maintenance URL"))?;
            let db = Database::connect(maint_url).await.with_context(|| {
                format!(
                    "failed to connect to MySQL server `{}`",
                    redact_database_url(maint_url)
                )
            })?;

            let quoted = quote_ident(db_name, DbBackendKind::Mysql);
            let clause = if if_not_exists { "IF NOT EXISTS " } else { "" };
            db.execute_unprepared(&format!("CREATE DATABASE {clause}{quoted}"))
                .await
                .with_context(|| format!("failed to create MySQL database `{db_name}`"))?;
            let _ = db.close().await;
            Ok(format!("Created MySQL database `{db_name}`."))
        }
    }
}

/// Drops the database referenced by `database_url`.
///
/// Refuses to run unless `force == true`.
///
/// # Errors
///
/// Returns an error if `force` is `false`, the URL is invalid, the database does not exist when
/// `!if_exists`, or the drop operation fails.
pub async fn drop_database(database_url: &str, force: bool, if_exists: bool) -> Result<String> {
    if !force {
        bail!("refusing to drop database without confirmation: pass --force to drop database");
    }

    let parsed = parse_database_url(database_url)?;

    match parsed.backend {
        DbBackendKind::Sqlite => {
            let path = parsed
                .sqlite_path
                .ok_or_else(|| anyhow::anyhow!("SQLite URL must specify a database file path"))?;
            if !path.exists() {
                if if_exists {
                    return Ok(format!(
                        "SQLite database `{}` does not exist; nothing to drop.",
                        path.display()
                    ));
                }
                bail!(
                    "SQLite database `{}` does not exist (pass `--if-exists` to ignore)",
                    path.display()
                );
            }
            fs::remove_file(&path)
                .with_context(|| format!("failed to remove SQLite file `{}`", path.display()))?;
            for suffix in ["-wal", "-shm"] {
                let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
                if sidecar.exists() {
                    let _ = fs::remove_file(&sidecar);
                }
            }
            Ok(format!("Dropped SQLite database `{}`.", path.display()))
        }
        DbBackendKind::Postgres => {
            let db_name = parsed.database_name.as_deref().ok_or_else(|| {
                anyhow::anyhow!("PostgreSQL URL must include a database name to drop")
            })?;
            validate_sql_identifier(db_name)?;
            let maint_url = parsed
                .maintenance_url
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("missing PostgreSQL maintenance URL"))?;
            let db = Database::connect(maint_url).await.with_context(|| {
                format!(
                    "failed to connect to PostgreSQL maintenance database `{}`",
                    redact_database_url(maint_url)
                )
            })?;

            let quoted = quote_ident(db_name, DbBackendKind::Postgres);
            let clause = if if_exists { "IF EXISTS " } else { "" };
            db.execute_unprepared(&format!("DROP DATABASE {clause}{quoted}"))
                .await
                .with_context(|| format!("failed to drop PostgreSQL database `{db_name}`"))?;
            let _ = db.close().await;
            Ok(format!("Dropped PostgreSQL database `{db_name}`."))
        }
        DbBackendKind::Mysql => {
            let db_name = parsed
                .database_name
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("MySQL URL must include a database name to drop"))?;
            validate_sql_identifier(db_name)?;
            let maint_url = parsed
                .maintenance_url
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("missing MySQL maintenance URL"))?;
            let db = Database::connect(maint_url).await.with_context(|| {
                format!(
                    "failed to connect to MySQL server `{}`",
                    redact_database_url(maint_url)
                )
            })?;

            let quoted = quote_ident(db_name, DbBackendKind::Mysql);
            let clause = if if_exists { "IF EXISTS " } else { "" };
            db.execute_unprepared(&format!("DROP DATABASE {clause}{quoted}"))
                .await
                .with_context(|| format!("failed to drop MySQL database `{db_name}`"))?;
            let _ = db.close().await;
            Ok(format!("Dropped MySQL database `{db_name}`."))
        }
    }
}

/// Connects to `database_url` and executes `SELECT 1` to verify connectivity.
///
/// Returns a human-readable summary containing the backend name and redacted URL.
///
/// # Errors
///
/// Returns an error if the URL is invalid, connection fails, or `SELECT 1` fails.
pub async fn test_connection(database_url: &str) -> Result<String> {
    let backend = parse_database_url(database_url)?.backend;
    let redacted = redact_database_url(database_url);
    let db = Database::connect(database_url)
        .await
        .with_context(|| format!("failed to connect to database `{redacted}`"))?;

    db.query_one_raw(Statement::from_string(backend.to_sea_orm(), "SELECT 1"))
        .await
        .with_context(|| format!("connection test query `SELECT 1` failed on `{redacted}`"))?;

    let _ = db.close().await;
    Ok(format!("Connected to {} ({redacted}).", backend.as_str()))
}

/// Structured result of executing a SQL query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryOutput {
    /// Column names returned by a result-producing query.
    pub columns: Vec<String>,
    /// Stringified row values matching [`Self::columns`].
    pub rows: Vec<Vec<String>>,
    /// Affected row count for DDL/DML statements.
    pub rows_affected: Option<u64>,
    /// JSON object representation of each returned row.
    pub json_rows: Vec<serde_json::Value>,
}

/// Executes an arbitrary SQL query against `database_url` and renders the result styled with
/// `theme` (JSON output is never styled).
///
/// Result-returning statements (`SELECT`, `PRAGMA`, `SHOW`, `EXPLAIN`, `WITH`, or statements
/// containing `RETURNING`) are rendered as an aligned [`Table`] or pretty-printed JSON array.
/// Other statements (DDL/DML) report the number of affected rows.
///
/// # Errors
///
/// Returns an error if connecting to the database, executing the SQL, or serializing the output
/// fails.
pub async fn run_query_styled(
    database_url: &str,
    sql: &str,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        bail!("SQL query cannot be empty");
    }

    let backend = parse_database_url(database_url)?.backend;
    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    let output = if is_result_query(trimmed) {
        let stmt = Statement::from_string(backend.to_sea_orm(), trimmed.to_owned());
        let results = db
            .query_all_raw(stmt)
            .await
            .context("failed to execute SQL query")?;

        let columns = results
            .first()
            .map(sea_orm::QueryResult::column_names)
            .unwrap_or_default();

        let mut json_rows = Vec::with_capacity(results.len());
        let mut rows = Vec::with_capacity(results.len());

        for qr in &results {
            let mut json_val = JsonValue::from_query_result(qr, "")
                .context("failed to decode SQL query row as JSON")?;
            if let Some(obj) = json_val.as_object_mut() {
                for (idx, col) in columns.iter().enumerate() {
                    if matches!(obj.get(col), None | Some(serde_json::Value::Null))
                        && let Some(recovered) = decode_untyped_cell(qr, idx)
                    {
                        obj.insert(col.clone(), recovered);
                    }
                }
            }
            let row_cells: Vec<String> = columns
                .iter()
                .map(|col| format_json_cell(json_val.get(col)))
                .collect();
            rows.push(row_cells);
            json_rows.push(json_val);
        }

        QueryOutput {
            columns,
            rows,
            rows_affected: None,
            json_rows,
        }
    } else {
        let exec = db
            .execute_unprepared(trimmed)
            .await
            .context("failed to execute SQL statement")?;
        QueryOutput {
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: Some(exec.rows_affected()),
            json_rows: Vec::new(),
        }
    };

    let _ = db.close().await;
    render_query_output(&output, format, theme)
}

fn decode_untyped_cell(qr: &sea_orm::QueryResult, idx: usize) -> Option<serde_json::Value> {
    if let Ok(Some(v)) = qr.try_get_by_index::<Option<i64>>(idx) {
        return Some(serde_json::json!(v));
    }
    if let Ok(Some(v)) = qr.try_get_by_index::<Option<f64>>(idx) {
        return serde_json::Number::from_f64(v).map(serde_json::Value::Number);
    }
    if let Ok(Some(v)) = qr.try_get_by_index::<Option<bool>>(idx) {
        return Some(serde_json::Value::Bool(v));
    }
    if let Ok(Some(v)) = qr.try_get_by_index::<Option<String>>(idx) {
        return Some(serde_json::Value::String(v));
    }
    None
}

fn is_result_query(sql: &str) -> bool {
    let stripped = strip_leading_sql_comments(sql);
    let upper = stripped.to_ascii_uppercase();
    let first_word = upper.split_whitespace().next().unwrap_or("");
    matches!(
        first_word,
        "SELECT" | "PRAGMA" | "SHOW" | "EXPLAIN" | "WITH" | "VALUES"
    ) || upper.contains(" RETURNING ")
        || upper.ends_with(" RETURNING *")
}

fn strip_leading_sql_comments(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start();
        if let Some(rest) = sql.strip_prefix("--") {
            sql = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(rest) = sql.strip_prefix("/*") {
            sql = rest.split_once("*/").map_or("", |(_, after)| after);
        } else {
            return sql;
        }
    }
}

fn format_json_cell(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => "NULL".to_owned(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn render_query_output(output: &QueryOutput, format: OutputFormat, theme: Theme) -> Result<String> {
    match format {
        OutputFormat::Json => {
            if let Some(affected) = output.rows_affected {
                serde_json::to_string_pretty(&serde_json::json!({
                    "rows_affected": affected
                }))
                .context("failed to serialize query result as JSON")
            } else {
                serde_json::to_string_pretty(&output.json_rows)
                    .context("failed to serialize query rows as JSON")
            }
        }
        OutputFormat::Table => {
            if let Some(affected) = output.rows_affected {
                let msg = format!("Query OK, {affected} row(s) affected.");
                if theme.is_enabled() {
                    return Ok(Console::new(theme, false).render_success(&msg));
                }
                return Ok(msg);
            }
            if output.columns.is_empty() {
                return Ok(if theme.is_enabled() {
                    theme.muted("(0 rows)")
                } else {
                    "(0 rows)".to_owned()
                });
            }
            let mut table = Table::new(output.columns.clone());
            for row in &output.rows {
                table.add_row(row.clone());
            }
            Ok(table.render_styled(theme))
        }
    }
}

/// Runs SQL seed files against `database_url`, executing each file inside its own transaction.
///
/// If `specific_file` is `Some`, only that file is executed. Otherwise all `*.sql` files in
/// `seeds_dir` (falling back to `<parent>/migrations/seeds` if `seeds_dir` does not exist) are
/// executed in lexicographical order.
///
/// # Errors
///
/// Returns an error if the seed file or directory cannot be read, or if any SQL statement fails.
pub async fn run_seeds(
    database_url: &str,
    seeds_dir: &Path,
    specific_file: Option<&Path>,
) -> Result<String> {
    let _ = parse_database_url(database_url)?;
    let seed_files = if let Some(file) = specific_file {
        if !file.is_file() {
            bail!("seed file `{}` does not exist", file.display());
        }
        vec![file.to_path_buf()]
    } else {
        let dir = if seeds_dir.is_dir() {
            seeds_dir.to_path_buf()
        } else if let Some(parent) = seeds_dir.parent() {
            let fallback = parent.join("migrations").join("seeds");
            if fallback.is_dir() {
                fallback
            } else {
                return Ok(format!(
                    "No seed files found (checked `{}` and `{}`).",
                    seeds_dir.display(),
                    fallback.display()
                ));
            }
        } else {
            return Ok(format!(
                "No seed directory found at `{}`.",
                seeds_dir.display()
            ));
        };

        let mut files = Vec::new();
        for entry in fs::read_dir(&dir)
            .with_context(|| format!("failed to read seeds directory `{}`", dir.display()))?
        {
            let path = entry?.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("sql") {
                files.push(path);
            }
        }
        files.sort();
        if files.is_empty() {
            return Ok(format!(
                "No `.sql` seed files found in `{}`.",
                dir.display()
            ));
        }
        files
    };

    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    let mut applied = Vec::new();
    for file in &seed_files {
        let sql = fs::read_to_string(file)
            .with_context(|| format!("failed to read seed file `{}`", file.display()))?;
        let statements = split_sql_statements(&sql);
        if statements.is_empty() {
            continue;
        }
        let txn = db
            .begin()
            .await
            .with_context(|| format!("failed to begin transaction for `{}`", file.display()))?;
        for stmt in &statements {
            txn.execute_unprepared(stmt).await.with_context(|| {
                format!("failed to execute seed statement in `{}`", file.display())
            })?;
        }
        txn.commit()
            .await
            .with_context(|| format!("failed to commit seed file `{}`", file.display()))?;
        let label = file
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| file.display().to_string(), ToOwned::to_owned);
        applied.push(label);
    }

    let _ = db.close().await;

    if applied.is_empty() {
        Ok("No executable SQL statements found in seed files.".to_owned())
    } else {
        Ok(format!(
            "Applied {} seed file(s): {}",
            applied.len(),
            applied.join(", ")
        ))
    }
}

/// Splits a SQL script into individual executable statements.
///
/// Respects single-quoted string literals (`'...'` with `''` escapes), double-quoted identifiers
/// (`"..."` with `""` escapes), `--` line comments, `/* ... */` block comments, and PostgreSQL
/// `$$...$$` / `$tag$...$tag$` dollar-quoted blocks.
#[must_use]
pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut start = 0;
    let mut statements = Vec::new();

    while i < len {
        match bytes[i] {
            b'\'' => {
                i += 1;
                while i < len {
                    if bytes[i] == b'\'' {
                        i += 1;
                        if i < len && bytes[i] == b'\'' {
                            i += 1;
                        } else {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'"' => {
                i += 1;
                while i < len {
                    if bytes[i] == b'"' {
                        i += 1;
                        if i < len && bytes[i] == b'"' {
                            i += 1;
                        } else {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'$' => {
                if let Some((tag_end, tag)) = parse_dollar_quote_tag(sql, i) {
                    i = tag_end;
                    if let Some(rel_end) = sql[i..].find(tag) {
                        i += rel_end + tag.len();
                    } else {
                        i = len;
                    }
                } else {
                    i += 1;
                }
            }
            b';' => {
                let candidate = sql[start..i].trim();
                if has_executable_sql(candidate) {
                    statements.push(candidate.to_owned());
                }
                i += 1;
                start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    let trailing = sql[start..].trim();
    if has_executable_sql(trailing) {
        statements.push(trailing.to_owned());
    }

    statements
}

fn parse_dollar_quote_tag(sql: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = sql.as_bytes();
    if bytes.get(start) != Some(&b'$') {
        return None;
    }
    let mut j = start + 1;
    while j < bytes.len() {
        let b = bytes[j];
        if b == b'$' {
            return Some((j + 1, &sql[start..=j]));
        }
        if !(b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        j += 1;
    }
    None
}

fn has_executable_sql(chunk: &str) -> bool {
    !strip_leading_sql_comments(chunk).trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_sqlite_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "veyrheim_cli_db_{label}_{}_{}.db",
            std::process::id(),
            uuid::Uuid::now_v7()
        ))
    }

    #[test]
    fn parses_database_urls_and_redacts_passwords() {
        for mem_url in ["sqlite::memory:", "sqlite://:memory:"] {
            let err = parse_database_url(mem_url).unwrap_err();
            assert!(
                err.to_string().contains("in-memory SQLite"),
                "expected in-memory SQLite rejection for `{mem_url}`, got: {err}"
            );
        }

        let sqlite_rel = parse_database_url("sqlite://data/app.db?mode=rwc").unwrap();
        assert_eq!(sqlite_rel.backend, DbBackendKind::Sqlite);
        assert_eq!(sqlite_rel.sqlite_path, Some(PathBuf::from("data/app.db")));

        let sqlite_plain = parse_database_url("sqlite:local.db").unwrap();
        assert_eq!(sqlite_plain.sqlite_path, Some(PathBuf::from("local.db")));

        let sqlite_abs = parse_database_url("sqlite:///tmp/test.db").unwrap();
        assert_eq!(sqlite_abs.sqlite_path, Some(PathBuf::from("/tmp/test.db")));

        let pg =
            parse_database_url("postgres://admin:s3cr3t@localhost:5432/bookstore?sslmode=disable")
                .unwrap();
        assert_eq!(pg.backend, DbBackendKind::Postgres);
        assert_eq!(pg.database_name.as_deref(), Some("bookstore"));
        assert_eq!(
            pg.maintenance_url.as_deref(),
            Some("postgres://admin:s3cr3t@localhost:5432/postgres?sslmode=disable")
        );
        assert_eq!(
            redact_database_url(&pg.raw),
            "postgres://admin:***@localhost:5432/bookstore?sslmode=disable"
        );

        let mysql =
            parse_database_url("mysql://root:pw@127.0.0.1:3306/app?charset=utf8mb4").unwrap();
        assert_eq!(mysql.backend, DbBackendKind::Mysql);
        assert_eq!(mysql.database_name.as_deref(), Some("app"));
        assert_eq!(
            mysql.maintenance_url.as_deref(),
            Some("mysql://root:pw@127.0.0.1:3306/?charset=utf8mb4")
        );
        assert_eq!(
            redact_database_url(&mysql.raw),
            "mysql://root:***@127.0.0.1:3306/app?charset=utf8mb4"
        );
    }

    #[test]
    fn splits_sql_statements_with_quotes_comments_and_dollar_blocks() {
        let script = r"
-- leading comment; with semicolon
CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT);
/* block comment; ignored */
INSERT INTO items (id, label) VALUES (1, 'a; b''c');
CREATE FUNCTION noop() RETURNS void AS $$
BEGIN
    PERFORM 1;
END;
$$ LANGUAGE plpgsql;
";
        let stmts = split_sql_statements(script);
        assert_eq!(stmts.len(), 3);
        assert!(stmts[0].contains("CREATE TABLE items"));
        assert!(stmts[1].contains("'a; b''c'"));
        assert!(stmts[2].contains("PERFORM 1;"));
    }

    #[allow(clippy::too_many_lines)]
    #[tokio::test]
    async fn full_sqlite_db_and_migrations_lifecycle() {
        let db_path = temp_sqlite_path("lifecycle");
        let work_dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_lifecycle_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        let migrations_dir = work_dir.join("migrations");
        let seeds_dir = work_dir.join("seeds");
        fs::create_dir_all(&migrations_dir).unwrap();
        fs::create_dir_all(&seeds_dir).unwrap();

        let url = format!("sqlite://{}?mode=rwc", db_path.display());

        let created = create_database(&url, false).await.unwrap();
        assert!(created.contains("Created SQLite database"));
        assert!(db_path.exists());
        assert!(create_database(&url, false).await.is_err());
        assert!(create_database(&url, true).await.is_ok());

        let conn_msg = test_connection(&url).await.unwrap();
        assert!(conn_msg.contains("sqlite"));

        let mig_path = migrations::generate_migration(
            &migrations_dir,
            "create_items",
            Some("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);"),
            Some("DROP TABLE items;"),
        )
        .unwrap();
        assert!(mig_path.is_file());

        let status_before = migrations::migration_status(&url, &migrations_dir)
            .await
            .unwrap();
        assert_eq!(status_before.pending_count, 1);
        assert_eq!(status_before.applied_count, 0);

        let up_report = migrations::migrate_up(&url, &migrations_dir, None, false)
            .await
            .unwrap();
        assert_eq!(up_report.executed.len(), 1);

        let status_after = migrations::migration_status(&url, &migrations_dir)
            .await
            .unwrap();
        assert_eq!(status_after.pending_count, 0);
        assert_eq!(status_after.applied_count, 1);

        let insert_out = run_query_styled(
            &url,
            "INSERT INTO items (id, name) VALUES (1, 'alpha')",
            OutputFormat::Table,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(insert_out.contains("1 row(s) affected"));

        let select_table = run_query_styled(
            &url,
            "SELECT id, name FROM items",
            OutputFormat::Table,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(select_table.contains("alpha"));

        let count_table = run_query_styled(
            &url,
            "SELECT COUNT(*) AS n FROM items",
            OutputFormat::Table,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(
            count_table.contains('1') && !count_table.contains("NULL"),
            "COUNT(*) on SQLite must decode integer instead of NULL, got:\n{count_table}"
        );

        let select_json = run_query_styled(
            &url,
            "SELECT id, name FROM items",
            OutputFormat::Json,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(select_json.contains("\"name\": \"alpha\""));

        let select_styled = run_query_styled(
            &url,
            "SELECT id, name FROM items",
            OutputFormat::Table,
            Theme::colored(),
        )
        .await
        .unwrap();
        assert!(select_styled.contains('\x1b'));
        assert!(select_styled.contains("alpha"));

        let select_styled_json = run_query_styled(
            &url,
            "SELECT id, name FROM items",
            OutputFormat::Json,
            Theme::colored(),
        )
        .await
        .unwrap();
        assert!(!select_styled_json.contains('\x1b'));
        assert!(select_styled_json.contains("\"name\": \"alpha\""));

        fs::write(
            seeds_dir.join("001_items.sql"),
            "INSERT INTO items (id, name) VALUES (2, 'beta');\n",
        )
        .unwrap();
        let seed_out = run_seeds(&url, &seeds_dir, None).await.unwrap();
        assert!(seed_out.contains("001_items.sql"));

        let down_report = migrations::migrate_down(&url, &migrations_dir, 1, false)
            .await
            .unwrap();
        assert_eq!(down_report.executed.len(), 1);

        let fresh_out = migrations::migrate_fresh(&url, &migrations_dir, true, Some(&seeds_dir))
            .await
            .unwrap();
        assert!(fresh_out.contains("Applied 1 migration(s)"));
        assert!(fresh_out.contains("001_items.sql"));

        assert!(drop_database(&url, false, false).await.is_err());
        let dropped = drop_database(&url, true, false).await.unwrap();
        assert!(dropped.contains("Dropped SQLite database"));
        assert!(!db_path.exists());

        let _ = fs::remove_dir_all(&work_dir);
    }

    #[tokio::test]
    async fn db_edge_cases_queries_seeds_and_error_paths() {
        let db_path = temp_sqlite_path("edge_cases");
        let work_dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_db_edges_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        let empty_seeds = work_dir.join("empty_seeds");
        let missing_seeds = work_dir.join("missing_seeds");
        let specific_seed = work_dir.join("one_seed.sql");
        fs::create_dir_all(&empty_seeds).unwrap();

        let url = format!("sqlite://{}?mode=rwc", db_path.display());

        assert!(drop_database(&url, true, false).await.is_err());
        let dropped_missing = drop_database(&url, true, true).await.unwrap();
        assert!(dropped_missing.contains("does not exist") || dropped_missing.contains("nothing"));

        assert!(test_connection("not-a-valid-url").await.is_err());

        create_database(&url, true).await.unwrap();
        let second_create = create_database(&url, true).await.unwrap();
        assert!(second_create.contains("already exists"));

        assert!(
            run_query_styled(&url, "   ", OutputFormat::Table, Theme::plain())
                .await
                .is_err()
        );
        assert!(
            run_query_styled(
                &url,
                "SELECT * FROM nonexistent_table",
                OutputFormat::Table,
                Theme::plain()
            )
            .await
            .is_err()
        );

        run_query_styled(
            &url,
            "CREATE TABLE types_test (i INTEGER, f REAL, s TEXT, b BOOLEAN, n TEXT)",
            OutputFormat::Json,
            Theme::plain(),
        )
        .await
        .unwrap();
        let insert_json = run_query_styled(
            &url,
            "INSERT INTO types_test (i, f, s, b, n) VALUES (42, 3.25, 'hello', 1, NULL)",
            OutputFormat::Json,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(insert_json.contains("\"rows_affected\": 1"));

        let typed_table = run_query_styled(
            &url,
            "SELECT i, f, s, b, n FROM types_test",
            OutputFormat::Table,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(typed_table.contains("42"));
        assert!(typed_table.contains("3.25"));
        assert!(typed_table.contains("hello"));
        assert!(typed_table.contains("NULL"));

        let empty_select = run_query_styled(
            &url,
            "SELECT i FROM types_test WHERE i = 999",
            OutputFormat::Table,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(empty_select.contains("(0 rows)"));

        let missing_msg = run_seeds(&url, &missing_seeds, None).await.unwrap();
        assert!(missing_msg.contains("No seed files found"));

        let empty_msg = run_seeds(&url, &empty_seeds, None).await.unwrap();
        assert!(empty_msg.contains("No `.sql` seed files found"));

        assert!(
            run_seeds(&url, &empty_seeds, Some(&work_dir.join("nope.sql")))
                .await
                .is_err()
        );

        fs::write(
            &specific_seed,
            "INSERT INTO types_test (i, f, s, b, n) VALUES (7, 1.5, 'seeded', 0, NULL);\n",
        )
        .unwrap();
        let seeded_msg = run_seeds(&url, &empty_seeds, Some(&specific_seed))
            .await
            .unwrap();
        assert!(seeded_msg.contains("one_seed.sql"));

        let _ = drop_database(&url, true, true).await;
        let _ = fs::remove_dir_all(&work_dir);
    }
}

//! File-backed SQLite, PostgreSQL, and MySQL database URL parsing, redaction, and connection
//! helpers shared between Veyrheim applications and `veyrheim-cli`.

use std::path::{Path, PathBuf};

use sea_orm::{Database, DatabaseBackend, DatabaseConnection, DbErr};

/// Supported relational database backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbBackendKind {
    /// File-backed SQLite embedded database.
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
    /// Returns [`DbErr::Custom`] if the URL scheme is missing or unsupported.
    pub fn from_url(url: &str) -> Result<Self, DbErr> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(DbErr::Custom(
                "DATABASE_URL must not be empty. Configure a file-backed sqlite://, postgres://, or mysql:// URL."
                    .to_owned(),
            ));
        }

        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("sqlite:") {
            Ok(Self::Sqlite)
        } else if lower.starts_with("postgres://") || lower.starts_with("postgresql://") {
            Ok(Self::Postgres)
        } else if lower.starts_with("mysql://") || lower.starts_with("mariadb://") {
            Ok(Self::Mysql)
        } else {
            let scheme = trimmed
                .split_once("://")
                .or_else(|| trimmed.split_once(':'))
                .map_or("<missing scheme>", |(prefix, _)| prefix);
            Err(DbErr::Custom(format!(
                "unsupported database URL scheme `{scheme}` in `{}` (expected `sqlite:`, `postgres://`, `postgresql://`, `mysql://`, or `mariadb://`)",
                redact_database_url(trimmed)
            )))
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

/// Parsed components of a validated database connection URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDatabaseUrl {
    /// Detected database backend.
    pub backend: DbBackendKind,
    /// Original trimmed connection URL.
    pub raw: String,
    /// Normalized URL ready for `SeaORM` (`mariadb://` rewritten to `mysql://`, SQLite receives
    /// `mode=rwc` when no explicit `mode=` query parameter is present).
    pub normalized: String,
    /// Target database name (for PostgreSQL/MySQL) or SQLite filename.
    pub database_name: Option<String>,
    /// Maintenance URL pointing to `/postgres` (PostgreSQL) or `/` (MySQL) for `CREATE/DROP DATABASE`.
    pub maintenance_url: Option<String>,
    /// Local filesystem path for file-backed SQLite URLs (`None` for server DBs).
    pub sqlite_path: Option<PathBuf>,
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

/// Parses and validates a database URL into its backend, normalized connection string, database
/// name, maintenance URL, and local SQLite file path.
///
/// Rejects empty URLs, unsupported schemes, and in-memory SQLite (`:memory:` or `mode=memory`).
///
/// # Errors
///
/// Returns [`DbErr::Custom`] if the URL is empty, malformed, uses an unsupported scheme, or
/// targets in-memory SQLite.
pub fn parse_database_url(url: &str) -> Result<ParsedDatabaseUrl, DbErr> {
    let trimmed = url.trim();
    let backend = DbBackendKind::from_url(trimmed)?;
    match backend {
        DbBackendKind::Sqlite => parse_sqlite_url(trimmed),
        DbBackendKind::Postgres | DbBackendKind::Mysql => parse_server_url(trimmed, backend),
    }
}

fn parse_sqlite_url(raw: &str) -> Result<ParsedDatabaseUrl, DbErr> {
    let rest_raw = raw.get(7..).unwrap_or_default();
    let (path_raw, query_part) = match rest_raw.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest_raw, None),
    };

    let is_memory_query = query_part.is_some_and(|query| {
        query
            .split('&')
            .any(|pair| pair.eq_ignore_ascii_case("mode=memory"))
    });
    let stripped_path = path_raw.strip_prefix("//").unwrap_or(path_raw);

    if stripped_path.is_empty() || stripped_path.eq_ignore_ascii_case(":memory:") || is_memory_query
    {
        return Err(DbErr::Custom(
            "in-memory SQLite (`:memory:`) is not supported; configure a file-backed sqlite:// URL (e.g. `sqlite://app.sqlite?mode=rwc`), postgres://, or mysql://."
                .to_owned(),
        ));
    }

    let file_str = if let Some(rest) = path_raw.strip_prefix("///") {
        format!("/{rest}")
    } else if let Some(rest) = path_raw.strip_prefix("//") {
        rest.to_owned()
    } else {
        path_raw.to_owned()
    };

    if file_str.is_empty() {
        return Err(DbErr::Custom(format!(
            "SQLite URL `{raw}` does not specify a database file path"
        )));
    }

    let normalized_prefix = format!("sqlite:{rest_raw}");
    let has_mode = query_part.is_some_and(|query| {
        query
            .split('&')
            .any(|pair| pair.to_ascii_lowercase().starts_with("mode="))
    });
    let normalized = if has_mode {
        normalized_prefix
    } else {
        let separator = if query_part.is_some() { '&' } else { '?' };
        format!("{normalized_prefix}{separator}mode=rwc")
    };

    let sqlite_path = PathBuf::from(&file_str);
    let database_name = sqlite_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(ToOwned::to_owned)
        .or(Some(file_str));

    Ok(ParsedDatabaseUrl {
        backend: DbBackendKind::Sqlite,
        raw: raw.to_owned(),
        normalized,
        database_name,
        maintenance_url: None,
        sqlite_path: Some(sqlite_path),
    })
}

fn parse_server_url(raw: &str, backend: DbBackendKind) -> Result<ParsedDatabaseUrl, DbErr> {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(DbErr::Custom(format!(
            "invalid database URL `{}`: missing `://`",
            redact_database_url(raw)
        )));
    };

    let (without_query, query) = match rest.split_once('?') {
        Some((before, q)) => (before, Some(q)),
        None => (rest, None),
    };

    let (authority, database_name) = match without_query.split_once('/') {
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
        return Err(DbErr::Custom(format!(
            "invalid database URL `{}`: missing host",
            redact_database_url(raw)
        )));
    }

    let lower_scheme = scheme.to_ascii_lowercase();
    let canonical_scheme = match lower_scheme.as_str() {
        "mariadb" => "mysql",
        other => other,
    };
    let normalized = format!("{canonical_scheme}://{rest}");

    let maint_path = match backend {
        DbBackendKind::Postgres => "/postgres",
        DbBackendKind::Mysql => "/",
        DbBackendKind::Sqlite => unreachable!(),
    };
    let maintenance_url = match query {
        Some(q) => format!("{canonical_scheme}://{authority}{maint_path}?{q}"),
        None => format!("{canonical_scheme}://{authority}{maint_path}"),
    };

    Ok(ParsedDatabaseUrl {
        backend,
        raw: raw.to_owned(),
        normalized,
        database_name,
        maintenance_url: Some(maintenance_url),
        sqlite_path: None,
    })
}

/// Validates a `DATABASE_URL` and returns a normalized connection string.
///
/// Accepts file-backed SQLite (`sqlite://...` or `sqlite:...`), PostgreSQL (`postgres://`,
/// `postgresql://`), and MySQL (`mysql://`, `mariadb://`, normalized to `mysql://` for
/// `sqlx-mysql`). Rejects empty URLs, unsupported schemes, and in-memory SQLite (`:memory:` or
/// `mode=memory`).
///
/// Scheme prefixes are lowercased, and file-backed SQLite URLs without an explicit `mode=` query
/// parameter receive `mode=rwc` so the database file is created on first connection.
///
/// # Errors
///
/// Returns [`DbErr::Custom`] if `database_url` is empty, uses `:memory:` SQLite, or uses an
/// unsupported scheme.
pub fn validate_database_url(database_url: &str) -> Result<String, DbErr> {
    parse_database_url(database_url).map(|parsed| parsed.normalized)
}

/// Validates `database_url`, ensures parent directories exist for file-backed SQLite databases,
/// and opens a `SeaORM` connection pool (`sqlx-sqlite` enables foreign-key enforcement per
/// connection by default).
///
/// # Errors
///
/// Returns [`DbErr`] if `database_url` is invalid, creating a SQLite parent directory fails, or
/// opening the connection fails.
pub async fn connect(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    let parsed = parse_database_url(database_url)?;

    if let Some(path) = parsed.sqlite_path.as_deref()
        && let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| {
            DbErr::Custom(format!(
                "Failed to create parent directory `{}` for SQLite database: {err}",
                parent.display()
            ))
        })?;
    }

    Database::connect(&parsed.normalized).await
}

/// Reads `DATABASE_URL` from the process environment and connects via [`connect`].
///
/// # Errors
///
/// Returns [`DbErr`] if `DATABASE_URL` is unset, invalid, or unreachable.
pub async fn connect_from_env() -> Result<DatabaseConnection, DbErr> {
    connect_from_env_var("DATABASE_URL").await
}

async fn connect_from_env_var(var_name: &str) -> Result<DatabaseConnection, DbErr> {
    let url = std::env::var(var_name).map_err(|_| {
        DbErr::Custom(
            "DATABASE_URL is not set. Configure a file-backed sqlite://, postgres://, or mysql:// URL in `.env` or your environment."
                .to_owned(),
        )
    })?;
    connect(&url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_normalizes_database_urls() {
        assert_eq!(
            validate_database_url("sqlite://app.sqlite").unwrap(),
            "sqlite://app.sqlite?mode=rwc"
        );
        assert_eq!(
            validate_database_url("sqlite://app.sqlite?cache=shared").unwrap(),
            "sqlite://app.sqlite?cache=shared&mode=rwc"
        );
        assert_eq!(
            validate_database_url("sqlite:///tmp/app.sqlite?mode=rwc").unwrap(),
            "sqlite:///tmp/app.sqlite?mode=rwc"
        );
        assert_eq!(
            validate_database_url("postgres://u:p@127.0.0.1:5432/shop").unwrap(),
            "postgres://u:p@127.0.0.1:5432/shop"
        );
        assert_eq!(
            validate_database_url("mysql://root:pw@127.0.0.1:3306/shop").unwrap(),
            "mysql://root:pw@127.0.0.1:3306/shop"
        );
        assert_eq!(
            validate_database_url("mariadb://root:pw@127.0.0.1:3306/shop").unwrap(),
            "mysql://root:pw@127.0.0.1:3306/shop"
        );
        assert_eq!(
            validate_database_url("POSTGRES://u:p@127.0.0.1:5432/shop").unwrap(),
            "postgres://u:p@127.0.0.1:5432/shop"
        );
        assert_eq!(
            validate_database_url("SQLITE://app.sqlite").unwrap(),
            "sqlite://app.sqlite?mode=rwc"
        );
        assert!(validate_database_url("").is_err());
        assert!(validate_database_url("sqlite::memory:").is_err());
        assert!(validate_database_url("sqlite://file.db?mode=memory").is_err());
        let bad_err = validate_database_url("postgress://admin:topsecret@host/db")
            .unwrap_err()
            .to_string();
        assert!(bad_err.contains("postgress"));
        assert!(!bad_err.contains("topsecret"));
    }

    #[tokio::test]
    async fn connect_creates_nested_sqlite_parent_directories() {
        let base_dir =
            std::env::temp_dir().join(format!("veyrheim_orm_nested_{}", uuid::Uuid::now_v7()));
        let db_path = base_dir.join("deep").join("nested").join("app.sqlite");
        assert!(!base_dir.exists());

        let url = format!("sqlite://{}", db_path.display());
        let db = connect(&url)
            .await
            .expect("connect should create nested parent directories");
        assert!(db_path.exists());

        drop(db);
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[tokio::test]
    async fn connect_from_env_errors_when_var_is_missing() {
        let missing_var = format!("VEYRHEIM_ORM_MISSING_URL_{}", uuid::Uuid::now_v7().simple());
        let err = connect_from_env_var(&missing_var)
            .await
            .expect_err("missing env var must fail")
            .to_string();
        assert!(err.contains("DATABASE_URL is not set"));
    }
}

//! File-backed SQLite, PostgreSQL, and MySQL database connection helpers for Veyrheim apps.

use std::path::Path;

use sea_orm::{Database, DatabaseConnection, DbErr};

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
    let trimmed = database_url.trim();
    if trimmed.is_empty() {
        return Err(DbErr::Custom(
            "DATABASE_URL must not be empty. Configure a file-backed sqlite://, postgres://, or mysql:// URL."
                .to_owned(),
        ));
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("sqlite:") {
        let rest_raw = trimmed.get(7..).unwrap_or_default();
        let rest = rest_raw.strip_prefix("//").unwrap_or(rest_raw);
        let (path_part, query_part) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };

        let is_memory_query = query_part.is_some_and(|query| {
            query
                .split('&')
                .any(|pair| pair.eq_ignore_ascii_case("mode=memory"))
        });

        if path_part.is_empty() || path_part.eq_ignore_ascii_case(":memory:") || is_memory_query {
            return Err(DbErr::Custom(
                "In-memory SQLite (`:memory:`) is not supported. Configure a file-backed sqlite:// URL, postgres://, or mysql://."
                    .to_owned(),
            ));
        }

        let normalized_prefix = format!("sqlite:{rest_raw}");
        let has_mode = query_part.is_some_and(|query| {
            query
                .split('&')
                .any(|pair| pair.to_ascii_lowercase().starts_with("mode="))
        });

        if has_mode {
            return Ok(normalized_prefix);
        }
        let separator = if query_part.is_some() { '&' } else { '?' };
        return Ok(format!("{normalized_prefix}{separator}mode=rwc"));
    }

    for (prefix, canonical) in [
        ("postgres://", "postgres://"),
        ("postgresql://", "postgresql://"),
        ("mysql://", "mysql://"),
        ("mariadb://", "mysql://"),
    ] {
        if lower.starts_with(prefix) {
            let suffix = trimmed.get(prefix.len()..).unwrap_or_default();
            return Ok(format!("{canonical}{suffix}"));
        }
    }

    let scheme = trimmed
        .split_once("://")
        .or_else(|| trimmed.split_once(':'))
        .map_or("<missing scheme>", |(prefix, _)| prefix);
    Err(DbErr::Custom(format!(
        "Unsupported DATABASE_URL scheme `{scheme}`. Supported backends: file-backed sqlite://, postgres://, postgresql://, mysql://, or mariadb://."
    )))
}

fn sqlite_file_path(normalized_url: &str) -> Option<&str> {
    if !normalized_url.to_ascii_lowercase().starts_with("sqlite:") {
        return None;
    }
    let rest = normalized_url.get(7..)?;
    let path_part = rest.split('?').next()?;
    let file_path = if path_part.starts_with("///") {
        &path_part[2..]
    } else if let Some(rel) = path_part.strip_prefix("//") {
        rel
    } else {
        path_part
    };
    if file_path.is_empty() {
        None
    } else {
        Some(file_path)
    }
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
    let normalized = validate_database_url(database_url)?;

    if let Some(path) = sqlite_file_path(&normalized)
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

    Database::connect(&normalized).await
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

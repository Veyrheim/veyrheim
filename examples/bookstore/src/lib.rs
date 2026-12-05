//! **Bookstore** — the reference example application for **Veyrheim**.
//!
//! Organized by vertical resource slice ([`author`], [`book`], [`review`]). Each resource folder
//! keeps its pure API contract at the root (`mod.rs`), with dedicated subfolders for `entity/`,
//! `mapper/`, `provider/`, and `processor/`.

pub mod auth;
pub mod author;
pub mod book;
pub mod landing;
pub mod quote;
pub mod review;
pub mod status;

use std::path::Path;

use axum::Router;
use axum::routing::get;
use chrono::Utc;
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, DbErr,
    EntityTrait, PaginatorTrait, Schema,
};
use uuid::Uuid;
use veyrheim::cache::{CachePurger, InMemoryCachePurger};
use veyrheim::openapi::OpenApiInfo;
use veyrheim::{App, BuildError, BuiltApp};

use crate::auth::{DEFAULT_JWT_SECRET, JwtAuthenticator, TracingLifecycleHook};
use crate::author::Author;
use crate::book::Book;
use crate::quote::FeaturedQuote;
use crate::review::Review;
use crate::status::BookStatus;

/// Bookstore example crate version.
///
/// # Examples
///
/// ```
/// assert!(!bookstore::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Loads environment variables from `.env.local` and `.env` (current working directory first,
/// then the `bookstore` crate directory) without overwriting variables already set in the process
/// environment.
pub fn load_env() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        Path::new(".env.local").to_path_buf(),
        Path::new(".env").to_path_buf(),
        manifest_dir.join(".env.local"),
        manifest_dir.join(".env"),
    ];
    for path in candidates {
        if path.is_file() {
            let _ = dotenvy::from_path(path);
        }
    }
}

/// Validates a `DATABASE_URL` and returns a normalized connection string.
///
/// Accepts file-backed SQLite (`sqlite://...` or `sqlite:...`), PostgreSQL (`postgres://`,
/// `postgresql://`), and MySQL (`mysql://`, `mariadb://`). Rejects empty URLs, unsupported
/// schemes, and in-memory SQLite (`:memory:` or `mode=memory`).
///
/// For file-backed SQLite URLs without an explicit `mode=` query parameter, `mode=rwc` is
/// appended so the database file is created on first connection.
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
        let rest = trimmed
            .get(7..)
            .unwrap_or_default()
            .strip_prefix("//")
            .unwrap_or_else(|| trimmed.get(7..).unwrap_or_default());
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
                "In-memory SQLite (:memory:) is not supported. Configure a file-backed sqlite:// URL (for example sqlite://bookstore.sqlite?mode=rwc), postgres://, or mysql://."
                    .to_owned(),
            ));
        }

        let has_mode = query_part.is_some_and(|query| {
            query
                .split('&')
                .any(|pair| pair.to_ascii_lowercase().starts_with("mode="))
        });

        if has_mode {
            return Ok(trimmed.to_owned());
        }
        let separator = if query_part.is_some() { '&' } else { '?' };
        return Ok(format!("{trimmed}{separator}mode=rwc"));
    }

    if lower.starts_with("postgres://")
        || lower.starts_with("postgresql://")
        || lower.starts_with("mysql://")
        || lower.starts_with("mariadb://")
    {
        return Ok(trimmed.to_owned());
    }

    Err(DbErr::Custom(format!(
        "Unsupported DATABASE_URL `{trimmed}`. Supported backends: file-backed sqlite://, postgres://, postgresql://, mysql://, or mariadb://."
    )))
}

/// Reads and validates `DATABASE_URL` from the current process environment.
///
/// # Errors
///
/// Returns [`DbErr::Custom`] if `DATABASE_URL` is unset or invalid.
pub fn resolve_database_url() -> Result<String, DbErr> {
    let raw = std::env::var("DATABASE_URL").map_err(|_| {
        DbErr::Custom(
            "DATABASE_URL is not set. Copy examples/bookstore/.env.example to .env or export a file-backed sqlite://, postgres://, or mysql:// URL."
                .to_owned(),
        )
    })?;
    validate_database_url(&raw)
}

fn sqlite_file_path(normalized_url: &str) -> Option<&str> {
    if !normalized_url.to_ascii_lowercase().starts_with("sqlite:") {
        return None;
    }
    let rest = normalized_url.get(7..)?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let path = rest.split('?').next()?;
    if path.is_empty() { None } else { Some(path) }
}

/// Connects to `database_url` (file-backed SQLite, PostgreSQL, or MySQL) and creates the
/// `authors`, `books`, and `reviews` tables if they do not already exist.
///
/// # Errors
///
/// Returns [`DbErr`] if `database_url` is invalid (including `:memory:` SQLite), if creating a
/// SQLite parent directory fails, or if connecting or running DDL fails.
pub async fn setup_database(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    let normalized_url = validate_database_url(database_url)?;

    if let Some(path) = sqlite_file_path(&normalized_url)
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

    let db = Database::connect(&normalized_url).await?;
    let backend = db.get_database_backend();
    if backend == DatabaseBackend::Sqlite {
        db.execute_unprepared("PRAGMA foreign_keys = ON").await?;
    }

    let schema = Schema::new(backend);

    let mut create_authors = schema.create_table_from_entity(author::entity::Entity);
    create_authors.if_not_exists();
    db.execute(&create_authors).await?;

    let mut create_books = schema.create_table_from_entity(book::entity::Entity);
    create_books.if_not_exists();
    db.execute(&create_books).await?;

    let mut create_reviews = schema.create_table_from_entity(review::entity::Entity);
    create_reviews.if_not_exists();
    db.execute(&create_reviews).await?;

    Ok(db)
}

/// Inserts sample authors, books, and reviews with UUID v7 primary keys when the database is empty.
///
/// Used by the dev server binary (`make dev`) so opening `/docs`, `/authors`, `/books`, or
/// `/reviews` in a browser immediately displays live JSON-LD / Hydra data.
///
/// # Errors
///
/// Returns [`DbErr`] if querying or inserting fails.
pub async fn seed_sample_data(db: &DatabaseConnection) -> Result<(), DbErr> {
    if author::entity::Entity::find().count(db).await? > 0 {
        return Ok(());
    }

    let herbert_id = Uuid::now_v7();
    let asimov_id = Uuid::now_v7();
    let simmons_id = Uuid::now_v7();

    for (id, name, bio) in [
        (
            herbert_id,
            "Frank Herbert",
            Some("Author of the Dune science fiction saga."),
        ),
        (
            asimov_id,
            "Isaac Asimov",
            Some("Prolific science fiction writer and biochemistry professor."),
        ),
        (simmons_id, "Dan Simmons", None),
    ] {
        author::entity::ActiveModel {
            id: Set(id),
            name: Set(name.to_owned()),
            bio: Set(bio.map(str::to_owned)),
        }
        .insert(db)
        .await?;
    }

    let dune_id = Uuid::now_v7();
    let foundation_id = Uuid::now_v7();
    let hyperion_id = Uuid::now_v7();
    let now = Utc::now();

    for (id, title, price, summary, published_year, author_id) in [
        (
            dune_id,
            "Dune",
            Decimal::new(1999, 2),
            Some("Desert planet epic by Frank Herbert."),
            1965,
            herbert_id,
        ),
        (
            foundation_id,
            "Foundation",
            Decimal::new(1550, 2),
            Some("Psychohistory and the fall of the Galactic Empire."),
            1951,
            asimov_id,
        ),
        (
            hyperion_id,
            "Hyperion",
            Decimal::new(1725, 2),
            None,
            1989,
            simmons_id,
        ),
    ] {
        book::entity::ActiveModel {
            id: Set(id),
            title: Set(title.to_owned()),
            price: Set(price),
            summary: Set(summary.map(str::to_owned)),
            published_year: Set(published_year),
            author_id: Set(author_id),
            published_at: Set(now),
        }
        .insert(db)
        .await?;
    }

    for (book_id, reviewer_name, rating, comment) in [
        (
            dune_id,
            "Alice",
            5,
            Some("Timeless world-building and political intrigue."),
        ),
        (foundation_id, "Bob", 5, Some("Brilliant grand sweep.")),
    ] {
        review::entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            book_id: Set(book_id),
            reviewer_name: Set(reviewer_name.to_owned()),
            rating: Set(rating),
            comment: Set(comment.map(str::to_owned)),
            created_at: Set(now),
        }
        .insert(db)
        .await?;
    }

    Ok(())
}

/// Builds the configured Veyrheim [`BuiltApp`] for the bookstore `/api`.
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider or processor is missing.
pub fn build_app(db: &DatabaseConnection) -> Result<BuiltApp, BuildError> {
    build_app_with_jwt_secret(db, DEFAULT_JWT_SECRET)
}

/// Builds the full bookstore HTTP [`Router`] serving the HTML landing page at `/` alongside the
/// JSON-LD / Hydra API under `/api`.
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider, processor, or shared state is missing.
pub fn build_router(db: &DatabaseConnection) -> Result<Router, BuildError> {
    let api_router = build_app(db)?.into_router();
    Ok(Router::new()
        .route("/", get(landing::index))
        .merge(api_router))
}

/// Builds the bookstore [`BuiltApp`] using an explicit HS256 JWT signing secret and in-memory
/// cache invalidation.
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider, processor, or shared state is missing.
pub fn build_app_with_jwt_secret(
    db: &DatabaseConnection,
    jwt_secret: impl Into<String>,
) -> Result<BuiltApp, BuildError> {
    base_app_builder(db, jwt_secret)
        .cache_purger(InMemoryCachePurger::new())
        .build()
}

/// Builds the bookstore [`BuiltApp`] with an explicit HTTP cache purger backend (for example
/// `VarnishBanPurger`).
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider, processor, or shared state is missing.
pub fn build_app_with_cache_purger<C>(
    db: &DatabaseConnection,
    jwt_secret: impl Into<String>,
    cache_purger: C,
) -> Result<BuiltApp, BuildError>
where
    C: CachePurger,
{
    base_app_builder(db, jwt_secret)
        .cache_purger(cache_purger)
        .build()
}

fn base_app_builder(db: &DatabaseConnection, jwt_secret: impl Into<String>) -> App {
    App::new()
        .prefix("/api")
        .authenticator(JwtAuthenticator::new(jwt_secret))
        .hook(TracingLifecycleHook)
        .state(db.clone())
        .resource::<Author>()
        .resource::<Book>()
        .resource::<Review>()
        .resource::<BookStatus>()
        .resource::<FeaturedQuote>()
        .openapi_info(
            OpenApiInfo::new("Bookstore API", VERSION)
                .with_description("Reference JSON-LD / Hydra API built with Veyrheim.")
                .with_bearer_jwt_auth("bearerAuth"),
        )
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
}

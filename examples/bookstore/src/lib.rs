//! **Bookstore** — the reference example application for **Veyrheim**.
//!
//! Phase 1 demonstrates a complete `Book` CRUD API backed by `veyrheim-seaorm` providers and
//! processors with UUID v7 primary keys, JSON-LD / Hydra serialization, strict content
//! negotiation, OpenAPI 3.1, and Swagger UI.

pub mod entity;
pub mod resource;

use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, Database, DatabaseConnection, DbErr, EntityTrait,
    PaginatorTrait, Schema,
};
use uuid::Uuid;
use veyrheim::openapi::OpenApiInfo;
use veyrheim::{App, BuildError, BuiltApp};

use crate::resource::book::{
    Book, BookCollectionProvider, BookItemProvider, CreateBookProcessor, DeleteBookProcessor,
    UpdateBookProcessor,
};

/// Bookstore example crate version.
///
/// # Examples
///
/// ```
/// assert!(!bookstore::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Connects to `database_url` (for example `"sqlite::memory:"`) and creates the `books` table if
/// it does not already exist.
///
/// # Errors
///
/// Returns [`DbErr`] if connecting or running DDL fails.
pub async fn setup_database(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    let db = Database::connect(database_url).await?;
    let backend = db.get_database_backend();
    let schema = Schema::new(backend);
    let mut create_books = schema.create_table_from_entity(entity::book::Entity);
    create_books.if_not_exists();
    db.execute(&create_books).await?;
    Ok(db)
}

/// Inserts a small set of sample books with UUID v7 primary keys when the `books` table is empty.
///
/// Used by the dev server binary (`make dev`) so opening `/docs` or `/books` in a browser
/// immediately displays live JSON-LD / Hydra data.
///
/// # Errors
///
/// Returns [`DbErr`] if querying or inserting fails.
pub async fn seed_sample_books(db: &DatabaseConnection) -> Result<(), DbErr> {
    if entity::book::Entity::find().count(db).await? > 0 {
        return Ok(());
    }

    let samples = [
        (
            "Dune",
            Decimal::new(1999, 2),
            Some("Desert planet epic by Frank Herbert."),
            1965,
        ),
        (
            "Foundation",
            Decimal::new(1550, 2),
            Some("Psychohistory and the fall of the Galactic Empire."),
            1951,
        ),
        (
            "Hyperion",
            Decimal::new(1725, 2),
            Some("Seven pilgrims travel to the Time Tombs on Hyperion."),
            1989,
        ),
    ];

    for (title, price, summary, published_year) in samples {
        entity::book::ActiveModel {
            id: Set(Uuid::now_v7()),
            title: Set(title.to_owned()),
            price: Set(price),
            summary: Set(summary.map(str::to_owned)),
            published_year: Set(published_year),
        }
        .insert(db)
        .await?;
    }

    Ok(())
}

/// Builds the configured Veyrheim [`BuiltApp`] for the bookstore API.
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider or processor is missing.
pub fn build_app(db: &DatabaseConnection) -> Result<BuiltApp, BuildError> {
    App::new()
        .provider(BookItemProvider::new(db.clone()))
        .provider(BookCollectionProvider::new(db.clone()))
        .processor(CreateBookProcessor::new(db.clone()))
        .processor(UpdateBookProcessor::new(db.clone()))
        .processor(DeleteBookProcessor::new(db.clone()))
        .resource::<Book>()
        .openapi_info(
            OpenApiInfo::new("Bookstore API", VERSION)
                .with_description("Reference JSON-LD / Hydra API built with Veyrheim and SeaORM."),
        )
        .docs("/docs")
        .build()
}

//! **Bookstore** — the reference example application for **Veyrheim**.
//!
//! Phase 1 demonstrates a complete `Book` CRUD API backed by `veyrheim-seaorm` providers and
//! processors, JSON-LD / Hydra serialization, strict content negotiation, OpenAPI 3.1, and
//! Swagger UI.

pub mod entity;
pub mod resource;

use sea_orm::{ConnectionTrait, Database, DatabaseConnection, DbErr, Schema};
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

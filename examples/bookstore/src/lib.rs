//! **Bookstore** — the reference example application for **Veyrheim**.
//!
//! Organized by vertical resource slice ([`author`], [`book`], [`review`]). Each resource folder
//! keeps its pure API contract at the root (`mod.rs`), with dedicated subfolders for `entity/`,
//! `mapper/`, `provider/`, and `processor/`.

pub mod author;
pub mod book;
pub mod review;

use chrono::Utc;
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, Database, DatabaseConnection, DbErr, EntityTrait,
    PaginatorTrait, Schema,
};
use uuid::Uuid;
use veyrheim::openapi::OpenApiInfo;
use veyrheim::{App, BuildError, BuiltApp};

use crate::author::Author;
use crate::author::processor::{
    CreateAuthorProcessor, DeleteAuthorProcessor, UpdateAuthorProcessor,
};
use crate::author::provider::{AuthorCollectionProvider, AuthorItemProvider};
use crate::book::Book;
use crate::book::processor::{CreateBookProcessor, DeleteBookProcessor, UpdateBookProcessor};
use crate::book::provider::{
    AuthorBooksCollectionProvider, BookCollectionProvider, BookItemProvider,
};
use crate::review::Review;
use crate::review::processor::{CreateReviewProcessor, DeleteReviewProcessor};
use crate::review::provider::{
    BookReviewsCollectionProvider, ReviewCollectionProvider, ReviewItemProvider,
};

/// Bookstore example crate version.
///
/// # Examples
///
/// ```
/// assert!(!bookstore::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Connects to `database_url` (for example `"sqlite::memory:"`) and creates the `authors`,
/// `books`, and `reviews` tables if they do not already exist.
///
/// # Errors
///
/// Returns [`DbErr`] if connecting or running DDL fails.
pub async fn setup_database(database_url: &str) -> Result<DatabaseConnection, DbErr> {
    let db = Database::connect(database_url).await?;
    let backend = db.get_database_backend();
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

/// Builds the configured Veyrheim [`BuiltApp`] for the bookstore API.
///
/// # Errors
///
/// Returns [`BuildError`] if any required provider or processor is missing.
pub fn build_app(db: &DatabaseConnection) -> Result<BuiltApp, BuildError> {
    App::new()
        // Author providers & processors
        .provider(AuthorItemProvider::new(db.clone()))
        .provider(AuthorCollectionProvider::new(db.clone()))
        .processor(CreateAuthorProcessor::new(db.clone()))
        .processor(UpdateAuthorProcessor::new(db.clone()))
        .processor(DeleteAuthorProcessor::new(db.clone()))
        // Book providers & processors
        .provider(BookItemProvider::new(db.clone()))
        .provider(BookCollectionProvider::new(db.clone()))
        .provider(AuthorBooksCollectionProvider::new(db.clone()))
        .processor(CreateBookProcessor::new(db.clone()))
        .processor(UpdateBookProcessor::new(db.clone()))
        .processor(DeleteBookProcessor::new(db.clone()))
        // Review providers & processors
        .provider(ReviewItemProvider::new(db.clone()))
        .provider(ReviewCollectionProvider::new(db.clone()))
        .provider(BookReviewsCollectionProvider::new(db.clone()))
        .processor(CreateReviewProcessor::new(db.clone()))
        .processor(DeleteReviewProcessor::new(db.clone()))
        // Resources
        .resource::<Author>()
        .resource::<Book>()
        .resource::<Review>()
        .openapi_info(
            OpenApiInfo::new("Bookstore API", VERSION)
                .with_description("Reference JSON-LD / Hydra API built with Veyrheim and SeaORM."),
        )
        .docs("/docs")
        .redoc("/redoc")
        .scalar("/scalar")
        .build()
}

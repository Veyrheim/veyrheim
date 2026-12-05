//! `Book` API resource contract and SeaORM state providers/processors.

use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryOrder};
use uuid::Uuid;
use veyrheim::seaorm::{SeaOrmResultExt, paginate};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};

use crate::entity;

/// Public API contract for a book resource.
///
/// Contains zero database or object-mapper attributes; all persistence and mapping is owned
/// explicitly by the providers and processors below.
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    description = "A book available in the bookstore catalog.",
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    /// Canonical time-ordered UUID v7 book identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Book title.
    #[api(read, write, iri = "https://schema.org/name")]
    pub title: String,

    /// Retail price.
    #[api(read, write)]
    pub price: Decimal,

    /// Optional book summary.
    #[api(read, write)]
    pub summary: Option<String>,

    /// Publication year.
    #[api(read, write)]
    pub published_year: i32,
}

fn to_book(model: entity::book::Model) -> Book {
    Book {
        id: model.id,
        title: model.title,
        price: model.price,
        summary: model.summary,
        published_year: model.published_year,
    }
}

/// Loads a single [`Book`] by UUID v7 identifier from SeaORM.
pub struct BookItemProvider {
    db: DatabaseConnection,
}

impl BookItemProvider {
    /// Creates a new [`BookItemProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        let model = entity::book::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_book))
    }
}

/// Loads a paginated collection of [`Book`] resources from SeaORM ordered by UUID v7 creation time.
pub struct BookCollectionProvider {
    db: DatabaseConnection,
}

impl BookCollectionProvider {
    /// Creates a new [`BookCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        let query = entity::book::Entity::find().order_by_asc(entity::book::Column::Id);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}

/// Persists a newly created [`Book`] via SeaORM, generating a fresh UUID v7 primary key.
pub struct CreateBookProcessor {
    db: DatabaseConnection,
}

impl CreateBookProcessor {
    /// Creates a new [`CreateBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for CreateBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        let saved = entity::book::ActiveModel {
            id: Set(Uuid::now_v7()),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_book(saved)))
    }
}

/// Persists updates to an existing [`Book`] (merged via RFC 7396 `PATCH`).
pub struct UpdateBookProcessor {
    db: DatabaseConnection,
}

impl UpdateBookProcessor {
    /// Creates a new [`UpdateBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for UpdateBookProcessor {
    async fn process(
        &self,
        book: Book,
        ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        let id = ctx.previous_data().map_or(book.id, |previous| previous.id);

        let updated = entity::book::ActiveModel {
            id: Set(id),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_book(updated)))
    }
}

/// Deletes an existing [`Book`] from SeaORM.
pub struct DeleteBookProcessor {
    db: DatabaseConnection,
}

impl DeleteBookProcessor {
    /// Creates a new [`DeleteBookProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Book> for DeleteBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        entity::book::Entity::delete_by_id(book.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

//! `Book` API resource contract and SeaORM state providers/processors.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::SimpleExpr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoSimpleExpr, JoinType,
    QueryFilter, QuerySelect, RelationTrait,
};
use uuid::Uuid;
use veyrheim::seaorm::{
    SeaOrmQueryExt, SeaOrmResultExt, ensure_iri_exists, paginate, paginate_cursor,
};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, Iri, ItemContext, ItemProvider,
    Page, ProcessContext, Processor,
};

use crate::entity;
use crate::resource::author::Author;

/// Public API contract for a book resource.
///
/// Contains zero database or object-mapper attributes; all persistence and mapping is owned
/// explicitly by the providers and processors below.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    description = "A book available in the bookstore catalog.",
    property_filter,
    pagination(
        items_per_page = 30,
        max_items_per_page = 100,
        client_items_per_page = true,
        client_partial = true,
        cursor = true,
    ),
    order(title = "asc"),
    related_filter(path = "author.name", kind = "search", strategy = "partial", case_insensitive),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        put(provider = BookItemProvider, processor = UpdateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
        subresource(
            name = "author_books",
            path = "/authors/{author_id}/books",
            uri_variables(author_id: Uuid),
            provider = AuthorBooksCollectionProvider,
            summary = "Retrieve books written by a specific author",
        ),
    ),
)]
pub struct Book {
    /// Canonical time-ordered UUID v7 book identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Book title.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name"
    )]
    #[garde(length(min = 1, max = 255))]
    pub title: String,

    /// Retail price.
    #[api(read, write, filter(range), sortable)]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(10_000)))]
    pub price: Decimal,

    /// Optional book summary.
    #[api(read, write, filter(exists))]
    pub summary: Option<String>,

    /// Publication year.
    #[api(read, write, filter(numeric), sortable)]
    #[garde(range(min = 1400, max = 2100))]
    pub published_year: i32,

    /// IRI reference to the book's [`Author`] (for example `"/authors/019..."`).
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,

    /// Timestamp when this book was added to the catalog.
    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}

pub(crate) fn to_book(model: entity::book::Model) -> Book {
    Book {
        id: model.id,
        title: model.title,
        price: model.price,
        summary: model.summary,
        published_year: model.published_year,
        author: Iri::from_id(model.author_id),
        published_at: model.published_at,
    }
}

/// Exhaustive compile-time property → SeaORM column mapping.
///
/// Adding any new `filter(...)`, `sortable`, or `related_filter(...)` attribute on [`Book`] causes
/// a compile error here until explicitly mapped.
fn book_column(prop: BookFilterable) -> SimpleExpr {
    match prop {
        BookFilterable::Title => entity::book::Column::Title.into_simple_expr(),
        BookFilterable::Price => entity::book::Column::Price.into_simple_expr(),
        BookFilterable::Summary => entity::book::Column::Summary.into_simple_expr(),
        BookFilterable::PublishedYear => entity::book::Column::PublishedYear.into_simple_expr(),
        BookFilterable::Author => entity::book::Column::AuthorId.into_simple_expr(),
        BookFilterable::PublishedAt => entity::book::Column::PublishedAt.into_simple_expr(),
        BookFilterable::AuthorName => entity::author::Column::Name.into_simple_expr(),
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

/// Loads a filtered, sorted, paginated collection of [`Book`] resources from SeaORM.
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
        let mut query = entity::book::Entity::find();
        if ctx.filters().author_name.is_some() {
            query = query.join(JoinType::InnerJoin, entity::book::Relation::Author.def());
        }
        query = query.apply_filters(ctx.filters(), book_column);

        if ctx.pagination().cursor().is_some() {
            return paginate_cursor(
                query,
                entity::book::Column::Id,
                ctx.pagination(),
                &self.db,
                |m| m.id,
                to_book,
            )
            .await;
        }

        query = query.apply_order(ctx.order(), book_column);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}

/// Loads all [`Book`] resources belonging to a specific author (`/authors/{author_id}/books`).
pub struct AuthorBooksCollectionProvider {
    db: DatabaseConnection,
}

impl AuthorBooksCollectionProvider {
    /// Creates a new [`AuthorBooksCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Book, BookAuthorBooksUriVariables> for AuthorBooksCollectionProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Book, BookAuthorBooksUriVariables>,
    ) -> Result<Page<Book>, ApiError> {
        let author_id = ctx.uri_variables().author_id;
        let query = entity::book::Entity::find()
            .filter(entity::book::Column::AuthorId.eq(author_id))
            .apply_filters(ctx.filters(), book_column)
            .apply_order(ctx.order(), book_column);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}

/// Persists a newly created [`Book`] via SeaORM, validating that its [`Author`] IRI exists and
/// generating a fresh UUID v7 primary key.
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
        ensure_iri_exists::<entity::author::Entity, _, _>(&book.author, &self.db, "author").await?;

        let saved = entity::book::ActiveModel {
            id: Set(Uuid::now_v7()),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
            author_id: Set(*book.author.id()),
            published_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_book(saved)))
    }
}

/// Persists updates (`PUT` / `PATCH`) to an existing [`Book`], preserving non-writable fields.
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
        ensure_iri_exists::<entity::author::Entity, _, _>(&book.author, &self.db, "author").await?;

        let (id, published_at) = ctx
            .previous_data()
            .map_or((book.id, book.published_at), |prev| {
                (prev.id, prev.published_at)
            });

        let updated = entity::book::ActiveModel {
            id: Set(id),
            title: Set(book.title),
            price: Set(book.price),
            summary: Set(book.summary),
            published_year: Set(book.published_year),
            author_id: Set(*book.author.id()),
            published_at: Set(published_at),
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

# Quickstart (Phase 1 MVP)

This guide walks through declaring a Veyrheim API resource, implementing explicit state providers
and processors, and mounting the JSON-LD / Hydra API with Swagger UI on Axum.

## 1. Declare the API Resource Contract

An API resource struct describes only the public JSON-LD contract. Never place database or
object-mapper attributes on a resource:

```rust,ignore
use rust_decimal::Decimal;
use veyrheim::{ApiResource, Uuid};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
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
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, iri = "https://schema.org/name")]
    pub title: String,
    #[api(read, write)]
    pub price: Decimal,
    #[api(read, write)]
    pub summary: Option<String>,
    #[api(read, write)]
    pub published_year: i32,
}
```

At compile time, `#[derive(ApiResource)]` generates:
- `Book::METADATA: &'static ResourceMetadata`
- Typed DTOs: `BookRead`, `BookWrite`, and `BookPatch` (using `PatchField<T>` for RFC 7396 merge patch)
- Static checks ensuring every declared provider/processor implements the right trait for `Book`

## 2. Implement Explicit Providers & Processors

Providers and processors own all data access and mapping (SQL, HTTP, or in-memory). With
`veyrheim-seaorm`:

```rust,ignore
use sea_orm::{DatabaseConnection, EntityTrait, QueryOrder};
use veyrheim::seaorm::{SeaOrmResultExt, paginate};
use veyrheim::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page, provider,
};

#[provider(db: DatabaseConnection)]
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        let model = entity::book::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_book))
    }
}

#[provider(db: DatabaseConnection)]
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        let query = entity::book::Entity::find().order_by_asc(entity::book::Column::Id);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}
```

`#[provider(...)]` and `#[processor(...)]` generate the backing struct, `const fn new(...)`, and
startup dependency injection from `App::state(...)`. Manual structs with explicit
`.provider(...)` / `.processor(...)` registration remain fully supported and override injected
instances whenever registered.

## 3. Build & Serve with Fail-Fast Validation

```rust,ignore
let router = veyrheim::App::new()
    .state(db.clone())
    .resource::<Book>()
    .docs("/docs")
    .build()?
    .into_router();
```

If any operation references an unregistered provider, processor, or missing shared `.state(...)`
dependency, `App::build()` fails immediately with a complete list of every missing binding.

## 4. Run the Bookstore Dev Server in Your Browser

```bash
make dev
```

This starts the seeded Bookstore API (pre-populated with sample books using UUID v7 primary keys)
and opens Swagger UI in your browser automatically:
- `GET http://127.0.0.1:3000/docs` — Swagger UI
- `GET http://127.0.0.1:3000/docs.json` — OpenAPI 3.1 document
- `GET http://127.0.0.1:3000/books` — JSON-LD / Hydra collection
- `POST http://127.0.0.1:3000/books` with `Content-Type: application/ld+json`
- `PATCH http://127.0.0.1:3000/books/{id}` with `Content-Type: application/merge-patch+json`

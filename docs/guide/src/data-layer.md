# Filters, Relations, Validation & Subresources

Phase 2 adds Veyrheim's full data-query, relation, validation, and pagination layer while keeping
API resources completely free of database or mapping attributes.

## 1. Typed Filters & Exhaustive `{Resource}Filterable` Mapping

Declare filters and sortable fields on resource properties (plus `related_filter(...)` for joined
paths and `custom_filter(...)` for `CustomFilter` implementations):

```rust,ignore
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Book",
    path = "/books",
    property_filter,
    order(title = "asc"),
    related_filter(path = "author.name", kind = "search", strategy = "partial", case_insensitive),
    operations(
        get_collection(provider = BookCollectionProvider),
        // ...
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial", case_insensitive), sortable)]
    #[garde(length(min = 1, max = 255))]
    pub title: String,
    #[api(read, write, filter(range), sortable)]
    pub price: Decimal,
    #[api(read, write, filter(exists))]
    pub summary: Option<String>,
    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,
    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}
```

`#[derive(ApiResource)]` generates `BookFilterable` and `BookFilters`. Inside your SeaORM
provider, map `BookFilterable` with an **exhaustive `match`**:

```rust,ignore
fn book_column(prop: BookFilterable) -> SimpleExpr {
    match prop {
        BookFilterable::Title => entity::book::Column::Title.into_simple_expr(),
        BookFilterable::Price => entity::book::Column::Price.into_simple_expr(),
        BookFilterable::Summary => entity::book::Column::Summary.into_simple_expr(),
        BookFilterable::Author => entity::book::Column::AuthorId.into_simple_expr(),
        BookFilterable::PublishedAt => entity::book::Column::PublishedAt.into_simple_expr(),
        BookFilterable::AuthorName => entity::author::Column::Name.into_simple_expr(),
    }
}
```

Adding a new filterable/sortable field on `Book` produces a compile error in `book_column` until
you explicitly map it. Invalid query values (`?price[between]=bad`, `?order[id]=asc`, etc.) fail
with `400 Bad Request` as a `hydra:Error` **before** your provider is called.

## 2. Relations: `Iri<T>` and `Embedded<T>`

- **`Iri<T>`** serializes as `"/authors/<uuid-v7>"` and route-validates incoming write payloads
  (`400` on malformed or foreign IRIs such as `"/books/<uuid>"`). Verify database existence inside
  processors via `veyrheim::seaorm::ensure_iri_exists` (returning `422 ConstraintViolation`).
- **`Embedded<T>`** lets providers choose between `Embedded::loaded(resource)` (serialized inline)
  and `Embedded::reference(iri)` (serialized as an IRI string). Set `#[api(max_depth = 1)]` to
  automatically compact deeper nested resources into their `@id` IRI strings.

## 3. Subresources

Declare subresource routes with strongly typed `uri_variables(...)`:

```rust,ignore
subresource(
    name = "author_books",
    path = "/authors/{author_id}/books",
    uri_variables(author_id: Uuid),
    provider = AuthorBooksCollectionProvider,
)
```

The macro generates `BookAuthorBooksUriVariables { pub author_id: Uuid }`, parses and validates
`{author_id}` (`400` if malformed), and passes it via `ctx.uri_variables().author_id`.

## 4. Validation & Validation Groups (`garde`)

Derive `garde::Validate` alongside `ApiResource`. Validation runs automatically after
denormalization (`POST`, `PUT`, `PATCH`) and before the processor runs, returning `422` with Hydra
`ConstraintViolation` entries whose `propertyPath` honors your configured `name_converter`.

Use `#[garde(context(ValidationContext))]`, `validation_groups = ["Default", "create"]` on
operations, and `veyrheim::when_group("create", rule)` for per-operation validation groups.

## 5. Name Converters, Named Groups, `PUT`, and Pagination Modes

- `#[api(name_converter = "camel_case")]` converts serialized DTO keys, query filter names,
  OpenAPI schemas, and validation `propertyPath` consistently.
- `#[api(groups(read = ["book:list", "book:detail"], write = ["book:write"]))]` +
  `normalization_groups = [...]` generates typed per-operation DTOs.
- `put(provider = ..., processor = ...)` replaces all writable fields while preserving non-writable
  fields from `previous_data`.
- Enable `pagination(client_partial = true, cursor = true)` to support `?partial=true` (no
  `COUNT(*)`) and `?cursor=<token>` keyset pagination alongside standard numbered pagination,
  complete with query-preserving `hydra:view` and `hydra:search` (`hydra:IriTemplate`).

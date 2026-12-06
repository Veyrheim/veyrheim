# Bookstore Reference API (`bookstore`)

Multi-driver reference JSON-LD and Hydra API built with [Veyrheim](https://veyrheim.dev), verified across SQLite, PostgreSQL 17, and MySQL 8.4.

## What it demonstrates

- Pure `#[derive(ApiResource)]` contracts (`Author`, `Book`, `Review`, `FeaturedQuote`, and `BookStatus` enum resource) with zero persistence attributes.
- Explicit SeaORM providers and processors alongside a non-SQL `FeaturedQuote` resource with property-level security redaction.
- Search, exact, range, date, and related filters, ordering, numbered/partial/cursor pagination, subresources (`/api/authors/{author_id}/books`, `/api/books/{book_id}/reviews`), and `camelCase` serialization.
- HS256 JWT authentication, role-guarded write operations, and a custom typed `POST /api/books/{id}/discount` operation.
- Strong SHA-256 `ETag`, `304 Not Modified`, `Cache-Tags`, and `VarnishBanPurger` IRI invalidation.
- OpenAPI 3.1 (`/docs.json`), Swagger UI (`/docs`), ReDoc (`/redoc`), Scalar (`/scalar`), Hydra Entrypoint (`/api`), and an HTML landing page (`/`).

## Quickstart

Run from the workspace root (`veyrheim/`):

```bash
# Start with hot reload and open http://127.0.0.1:3000/
make dev
```

Or run the SQLite HTTP integration suite:

```bash
cargo test -p bookstore --all-features
```

To also run the PostgreSQL 17 and MySQL 8.4 integration suites against `compose.yaml`:

```bash
docker compose up -d --wait
make test-db
docker compose down -v
```

## License

Licensed under the [MIT License](../../LICENSE.md).

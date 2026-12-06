# `veyrheim-orm`

[![crates.io](https://img.shields.io/crates/v/veyrheim-orm.svg)](https://crates.io/crates/veyrheim-orm)
[![docs.rs](https://docs.rs/veyrheim-orm/badge.svg)](https://docs.rs/veyrheim-orm)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

Reusable SeaORM helpers and generic CRUD handlers for [Veyrheim](https://veyrheim.dev) state providers and processors.

Veyrheim resources never carry database or ORM attributes. `veyrheim-orm` keeps persistence isolated inside mappers, providers, and processors while eliminating boilerplate across SQLite, PostgreSQL, and MySQL.

## Installation

Enable the `orm` feature on `veyrheim` (recommended) or depend on `veyrheim-orm` directly:

```toml
[dependencies]
veyrheim-orm = "0.5"
sea-orm = { version = "2", features = ["runtime-tokio-rustls", "sqlx-sqlite"] }
```

## Key exports

- **Generic CRUD handlers**: Implement `OrmResource` and `OrmMutableResource` in your mapper, then bind `OrmProvider<R>` / `OrmProcessor<R>` (or single-operation `OrmItemProvider<R>`, `OrmCollectionProvider<R>`, `OrmCreateProcessor<R>`, `OrmUpdateProcessor<R>`, `OrmDeleteProcessor<R>`) on `#[derive(ApiResource)]`.
- **Database connection helper**: `connect`, `connect_from_env`, and `validate_database_url` validate URLs, reject in-memory SQLite (`:memory:`), create missing SQLite parent directories, normalize `mariadb://` to `mysql://`, and redact credentials in error messages.
- **Query and pagination helpers**: `OrmQueryExt` (`.apply_filters(...)`, `.apply_order(...)` with exhaustive `{Resource}Filterable` matching), `paginate`, `paginate_cursor`, `ensure_iri_exists`, and `find_by_uri_variables`.
- **Error mapping**: `db_err_to_api_error` and `OrmResultExt` map unique/foreign-key/constraint/lock errors to `409 Conflict` or `422 Unprocessable Entity` and redact internal SQL errors behind `500 Internal Server Error`.

## Documentation and community

- [API documentation (`docs.rs/veyrheim-orm`)](https://docs.rs/veyrheim-orm)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0004: Data Layer Design](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0004-data-layer.md)
- [ADR 0008: Generic ORM Handlers](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0008-apidto-openapi-and-orm-handlers.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

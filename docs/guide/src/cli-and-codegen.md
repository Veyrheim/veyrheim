# CLI Scaffolding & TypeScript Code Generation

The `veyrheim-cli` crate provides the `veyrheim` binary for scaffolding projects, generating
vertical resource slices, and producing strict TypeScript SDKs from OpenAPI 3.1 specifications.

Install or invoke it directly from the workspace:

```bash
cargo install --path crates/veyrheim-cli
# or run via Cargo:
cargo run -p veyrheim-cli -- --help
```

## `veyrheim new` — Scaffold a New Project

Generates a complete Edition 2024 Veyrheim project with a starter resource, Axum binary, OpenAPI
3.1 + Swagger UI / ReDoc / Scalar endpoints, and an end-to-end `veyrheim-test` integration test:

```bash
# In-memory starter project (zero external database setup)
veyrheim new acme-api --resource Product

# SeaORM + SQLite starter project (entity, mapper, Filterable column map, CRUD processors)
veyrheim new acme-api --resource Product --seaorm --port 4000
```

Options:

- `--dir <path>` — target folder (defaults to `./<kebab-name>`)
- `--resource <Name>` — starter resource name (defaults to `Item`)
- `--seaorm` — include `sea-orm`, `veyrheim-seaorm`, entity, mapper, and SQLite schema bootstrap
- `--port <port>` — default bind port in `src/main.rs` (defaults to `3000`)
- `--force` — overwrite existing files

## `veyrheim make:resource` — Generate a Vertical Resource Slice

Generates a clean per-resource module keeping the pure API contract at `<snake>/mod.rs` (never
coupled to database entities) and explicit providers/processors in dedicated submodules:

```bash
# In-memory vertical slice
veyrheim make:resource BlogPost \
  --fields "title:String,body:String,summary:Option<String>"

# SeaORM vertical slice with entity/, mapper/, provider/, processor/
veyrheim make:resource Article \
  --seaorm \
  --id-type uuid \
  --operations get,get_collection,post,patch,delete \
  --fields "title:String,views:i32,summary:Option<String>"
```

Alias: `veyrheim make-resource`.

Generated layout (`--seaorm`):

```text
src/article/
├── mod.rs                 # Pure #[derive(ApiResource)] contract (zero DB attributes)
├── entity/mod.rs          # SeaORM DeriveEntityModel table definition
├── mapper/mod.rs          # Explicit Model -> Article & ArticleFilterable -> Column maps
├── provider/
│   ├── mod.rs
│   ├── item.rs            # #[provider(db: DatabaseConnection)] ItemProvider
│   └── collection.rs      # #[provider(db: DatabaseConnection)] CollectionProvider
└── processor/
    ├── mod.rs
    ├── create.rs          # #[processor(db: DatabaseConnection)] POST processor (UUID v7)
    ├── update.rs          # #[processor(db: DatabaseConnection)] PUT/PATCH processor
    └── delete.rs          # #[processor(db: DatabaseConnection)] DELETE processor
```

## `veyrheim generate:ts` — TypeScript Types & JSON-LD Client

Reads an OpenAPI 3.1 JSON document from a local file **or** directly from a live Veyrheim server
URL (for example `http://127.0.0.1:3000/docs.json`) and emits strict TypeScript interfaces plus a
typed `fetch`-based JSON-LD / Hydra client:

```bash
# Generate directly from a running bookstore dev server
veyrheim generate:ts \
  --input http://127.0.0.1:3000/docs.json \
  --output frontend/src/api/bookstore.ts \
  --client-name BookstoreClient

# Emit interfaces only to stdout from a saved OpenAPI file
veyrheim generate:ts \
  --input ./openapi.json \
  --output - \
  --types-only
```

Alias: `veyrheim generate-ts`.

What the generated TypeScript SDK handles automatically:

- JSON-LD metadata keys (`"@context"`, `"@id"`, `"@type"`) and Hydra keys (`"hydra:member"`,
  `"hydra:totalItems"`, `"hydra:view"`, `"hydra:search"`).
- OpenAPI 3.1 nullable unions (`string | null`), typed write/patch DTOs, and query parameter
  interfaces (including bracket filters like `"order[title]"` and array sparse fieldsets like
  `"properties[]"`).
- Strict content negotiation headers: `Accept: application/ld+json`, `Content-Type: application/ld+json`
  on `POST`/`PUT`, and `Content-Type: application/merge-patch+json` on `PATCH`.
- Typed `VeyrheimApiError` carrying `status`, `problem?: HydraError | HydraConstraintViolation`,
  and the raw `Response`.
- `@deprecated` JSDoc annotations preserved from operation overrides.

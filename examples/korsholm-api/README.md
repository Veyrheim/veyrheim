# Korsholm Atelier Commerce API (`korsholm-api`)

Production JSON-LD / Hydra e-commerce REST API for **Korsholm Atelier**, a Copenhagen ready-to-wear clothing brand, built end-to-end with **Veyrheim** and `veyrheim-cli`.

OpenAPI metadata, documentation UIs, health checks, root redirect, and cache purger settings are configured declaratively in `config/` (`config/veyrheim.toml`, `config/openapi.toml`, and `config/api_description.md`). Resources, custom DTOs, authenticators, voters, and lifecycle hooks use `#[api_resource]`, `#[api_dto]`, `#[authenticator]`, `#[voter]`, `#[hook]`, and `veyrheim::discover_modules!()` with `App::auto()`.

> **Database backend note:** `Cargo.toml`, `migrations/`, and `seeds/` are configured for file-backed SQLite (`sqlite://korsholm_api.sqlite?mode=rwc`, using `sqlx-sqlite` binary UUID hex literals and `INSERT OR IGNORE`). Switching to PostgreSQL or MySQL requires enabling the matching `sea-orm` driver feature and dialect SQL migrations/seeds.
>
> **Production secrets:** `JWT_SECRET` is required at startup (`>= 32` characters, non-placeholder); the server refuses to boot if it is unset, short, or left as the `.env.example` placeholder. Replace `.env` and do not load `seeds/` into production.

## Quickstart

Run from `examples/korsholm-api/`:

```bash
cd examples/korsholm-api

# 1. Create the SQLite database, apply migrations, and seed the catalog
veyrheim db:create --if-not-exists
veyrheim migrations:migrate
veyrheim db:seed

# 2. Run the API locally (or `veyrheim serve` for hot reload)
cargo run -p korsholm-api
```

Open `http://127.0.0.1:3000/` (redirects to Scalar interactive docs):

- **Scalar Reference**: `http://127.0.0.1:3000/api/scalar`
- **Swagger UI**: `http://127.0.0.1:3000/api/docs`
- **ReDoc**: `http://127.0.0.1:3000/api/redoc`
- **OpenAPI 3.1 Spec**: `http://127.0.0.1:3000/api/docs.json`
- **Hydra Entrypoint**: `http://127.0.0.1:3000/api`
- **Hydra API Documentation**: `http://127.0.0.1:3000/api/docs.jsonld`
- **Health Probe**: `http://127.0.0.1:3000/health`

## Seeded Sandbox Accounts

| Role | Email | Password |
| --- | --- | --- |
| Administrator | `admin@korsholm.studio` | `KorsholmAdmin2026!` |
| Customer | `claire.lindqvist@example.com` | `KorsholmCustomer2026!` |

Seeded promo codes: `WELCOME15` (15% off over 100 EUR), `WINTER50` (50 EUR off over 300 EUR), `ARCHIVE10` (inactive/expired).

## Domain Surface

- **Authentication** (`/api/auth/register`, `/api/auth/login`, `/api/auth/me`) — Argon2id password hashing + HS256 JWT bearer tokens.
- **Catalog & Inventory** (`/api/categories`, `/api/collections`, `/api/products`, `/api/variants`, `/api/variants/{id}/adjust-stock`) — related filtering (`category.name`), price ranges, sparse fieldsets, public cache headers + strong `ETag` / `304 Not Modified`, and automatic cache invalidation on writes.
- **Shopping Cart & Promotions** (`/api/cart`, `/api/carts`, `/api/cart-items`, `/api/promo-codes`, `/api/promo-codes/validate`) — SKU merging, stock guards, `rust_decimal` pricing arithmetic (20% VAT, free shipping over 200 EUR; stored as `REAL` in SQLite to match `sqlx-sqlite`).
- **Orders & Fulfillment** (`/api/carts/{id}/checkout`, `/api/orders`, `/api/orders/{id}/items`, `/api/orders/{id}/cancel`, `/api/orders/{id}/status`) — ACID transactional checkout with inventory decrement, immutable line-item snapshots, automatic stock restoration on cancellation, fulfillment state machine, and property-level redaction on `internal_notes`.
- **Account, Reviews & Reference** (`/api/users`, `/api/addresses`, `/api/reviews`, `/api/order-statuses`, `/api/clothing-sizes`) — owner-scoped queries, `OwnershipVoter` item isolation, and verified-purchase detection.

## CLI & SDK Workflow

```bash
veyrheim doctor
veyrheim db:schema:validate
veyrheim route:list
veyrheim debug:resource Product
veyrheim debug:security
veyrheim openapi:export --output openapi.json
veyrheim generate:ts --input openapi.json --output sdk/korsholm-client.ts --client-name KorsholmClient
cargo test
```

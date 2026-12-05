# Testing with `veyrheim-test`

`veyrheim-test` brings PHP API Platform's `ApiTestCase` ergonomics to Rust: you can exercise full
Axum JSON-LD / Hydra request pipelines **in-process**, with zero network sockets and optionally
zero database dependencies.

Add it to `[dev-dependencies]` (or enable the `test-utils` feature on `veyrheim` to access it as
`veyrheim::test`):

```toml
[dev-dependencies]
serde_json = "1"
veyrheim-test = "0.1"
```

## In-Process `TestClient`

`TestClient` wraps an `axum::Router` or `BuiltApp` and automatically sets:

- `Accept: application/ld+json` on all requests (unless overridden via `get_with_headers` or
  `with_header`).
- `Content-Type: application/ld+json` on `POST` and `PUT`.
- `Content-Type: application/merge-patch+json` on `PATCH`.

```rust,ignore
use serde_json::json;
use veyrheim_test::TestClient;

let client = TestClient::from_app(app);
let authed = client.with_bearer_token(jwt_token);

// Create and validate against the resource's JSON Schema Draft 2020-12
let created = authed
    .post("/books", &json!({ "title": "Dune", "author": "/authors/1" }))
    .await;

created
    .assert_created()
    .assert_jsonld_content_type()
    .assert_hydra_link_header("/docs.jsonld")
    .assert_matches_resource_schema::<Book>()
    .assert_json_contains(&json!({
        "@context": "/contexts/Book",
        "title": "Dune",
    }));

let iri = created.json()["@id"].as_str().unwrap().to_owned();

// Collection & Hydra pagination assertions
client
    .get("/books?page=1")
    .await
    .assert_ok()
    .assert_matches_collection_schema::<Book>()
    .assert_hydra_collection(Some(3), 2)
    .assert_hydra_view(&json!({
        "hydra:first": "/books?page=1",
        "hydra:next": "/books?page=2",
    }));

// Validation and Hydra error assertions
authed
    .post("/books", &json!({ "title": "" }))
    .await
    .assert_constraint_violation("title");

client
    .get("/books/019501a0-0000-7000-8000-000000000999")
    .await
    .assert_hydra_error(404);
```

## Available Assertions

| Helper / Method | What it checks |
| --- | --- |
| `assert_json_contains` | Recursive JSON subset match with exact JSON Pointer error paths |
| `assert_matches_resource_schema::<R>` | Validates JSON-LD item payload against `R`'s JSON Schema Draft 2020-12 |
| `assert_matches_collection_schema::<R>` | Validates `hydra:Collection` envelope, members, `hydra:view`, and `hydra:search` |
| `assert_hydra_collection` | Checks `@type == "hydra:Collection"`, `hydra:member.len()`, and optional `hydra:totalItems` |
| `assert_hydra_view` | Checks `hydra:view` (`@type == "hydra:PartialCollectionView"`) subset |
| `assert_hydra_error` | Validates `HydraError` JSON Schema and HTTP status |
| `assert_constraint_violation` | Validates `422` `ConstraintViolation` schema and checks a specific `propertyPath` |
| `assert_jsonld_content_type` | Verifies `Content-Type: application/ld+json` |
| `assert_hydra_link_header` | Verifies RFC 8288 `Link: </docs.jsonld>; rel="http://www.w3.org/ns/hydra/core#apiDocumentation"` |
| `assert_etag` / `assert_header` | Checks caching and custom HTTP headers (`ETag`, `Cache-Control`, `Vary`, `Sunset`, etc.) |

## Database-Free In-Memory Fakes

To test contracts, security rules, validation, caching, and Mercure decorators without a database:

- **`InMemoryStore<R>`** implements `ItemProvider`, `CollectionProvider`, and `Processor`
  (`POST`, `PUT`, `PATCH`, `DELETE`) for any `ApiResource` with `R::Id: Ord`.
  - `InMemoryStore::with_uuid_v7(|item, id| item.id = id)`
  - `InMemoryStore::with_sequential_i32(|item, id| item.id = id)`
  - `InMemoryStore::new(assign_id_fn)`
  - Pre-populate fixtures with `.seed(vec![...])`, inspect with `.all()`, `.len()`, `.get(&id)`.
- **`StaticFixtureProvider<R>`** serves an immutable slice for read-only `Get` and `GetCollection`
  resources.

```rust,ignore
use veyrheim_axum::App;
use veyrheim_test::{InMemoryStore, TestClient};

let store = InMemoryStore::<Gadget>::with_uuid_v7(|g, id| g.id = id);
let app = App::new()
    .provider(store.clone())
    .resource::<Gadget>()
    .build()?;
let client = TestClient::from_app(app);
```

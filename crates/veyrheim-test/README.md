# `veyrheim-test`

[![crates.io](https://img.shields.io/crates/v/veyrheim-test.svg)](https://crates.io/crates/veyrheim-test)
[![docs.rs](https://docs.rs/veyrheim-test/badge.svg)](https://docs.rs/veyrheim-test)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

In-process HTTP test client, JSON-LD and Hydra assertions, JSON Schema Draft 2020-12 validation, and in-memory state fakes for [Veyrheim](https://veyrheim.dev).

## Installation

Add `veyrheim-test` under `[dev-dependencies]` so test utilities stay out of production release binaries:

```toml
[dev-dependencies]
veyrheim-test = "0.5"
```

## Key exports

- `TestClient` and `TestResponse`: Sends `GET`, `POST`, `PUT`, `PATCH`, and `DELETE` requests directly through a `BuiltApp` or `axum::Router` without binding a TCP port, with fluent bearer tokens, headers, and status/JSON assertions.
- Assertions: `assert_json_contains`, `assert_matches_resource_schema`, `assert_matches_collection_schema`, `assert_hydra_collection`, `assert_hydra_view`, `assert_hydra_error`, `assert_constraint_violation`, and `validate_against_json_schema`.
- Fakes: `InMemoryStore` (thread-safe `ItemProvider`, `CollectionProvider`, and `Processor` supporting UUID v7, sequential integer, or custom IDs, plus numbered and partial pagination) and `StaticFixtureProvider`.

## Example

```rust,ignore
use serde_json::json;
use veyrheim_test::TestClient;

let client = TestClient::from_app(app).with_bearer_token(jwt);
client
    .post("/api/books", &json!({ "title": "Dune", "price": "19.99" }))
    .await
    .assert_created()
    .assert_jsonld_content_type()
    .assert_matches_resource_schema::<Book>()
    .assert_json_contains(&json!({ "title": "Dune" }));
```

## Documentation and community

- [API documentation (`docs.rs/veyrheim-test`)](https://docs.rs/veyrheim-test)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

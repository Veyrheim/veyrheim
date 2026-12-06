# `veyrheim-openapi`

[![crates.io](https://img.shields.io/crates/v/veyrheim-openapi.svg)](https://crates.io/crates/veyrheim-openapi)
[![docs.rs](https://docs.rs/veyrheim-openapi/badge.svg)](https://docs.rs/veyrheim-openapi)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

OpenAPI 3.1 and JSON-LD-flavored JSON Schema Draft 2020-12 generator for [Veyrheim](https://veyrheim.dev). Builds complete OpenAPI specifications directly from compile-time `ResourceMetadata` and `ApiDto` schema definitions.

## Installation

```toml
[dependencies]
veyrheim-openapi = "0.5"
```

## Capabilities

- `build_openapi` and `build_openapi_with_schemas`: Emit OpenAPI 3.1 documents with `servers`, `tags`, `contact`, `license`, `termsOfService`, `externalDocs`, security schemes, automatic operation security requirements, group-scoped schemas, `ApiDto` request/response schemas, deprecation and `Sunset` headers, filter parameters, and Hydra collection/error schemas.
- `OpenApiInfo`: Fluent metadata builder supporting bearer JWT, API key headers, custom servers, tags, and API prefixes.
- `schema`: Standalone JSON Schema Draft 2020-12 builders (`build_resource_json_schema`, `build_hydra_error_json_schema`, `build_constraint_violation_json_schema`).

## Example

```rust,ignore
use veyrheim_core::ApiResource;
use veyrheim_openapi::{OpenApiInfo, build_openapi};

let info = OpenApiInfo::new("Bookstore API", "1.0.0")
    .with_description("Catalog and review API.")
    .with_bearer_jwt("bearerAuth")
    .with_server("https://api.example.com", Some("Production"));

let spec = build_openapi(&info, &[Book::METADATA]);
```

## Documentation and community

- [API documentation (`docs.rs/veyrheim-openapi`)](https://docs.rs/veyrheim-openapi)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0008: `ApiDto`, OpenAPI 3.1 Customization, and ORM Handlers](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0008-apidto-openapi-and-orm-handlers.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

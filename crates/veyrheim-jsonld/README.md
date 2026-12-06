# `veyrheim-jsonld`

[![crates.io](https://img.shields.io/crates/v/veyrheim-jsonld.svg)](https://crates.io/crates/veyrheim-jsonld)
[![docs.rs](https://docs.rs/veyrheim-jsonld/badge.svg)](https://docs.rs/veyrheim-jsonld)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

JSON-LD and Hydra representation layer for [Veyrheim](https://veyrheim.dev). Transforms `veyrheim-core` metadata and typed DTOs into JSON-LD items, `hydra:Collection` responses, `@context` documents, Hydra `ApiDocumentation`, entrypoints, and RFC 9457-compatible `hydra:Error` payloads without any HTTP or database dependencies.

## Installation

```toml
[dependencies]
veyrheim-jsonld = "0.5"
```

## Capabilities

- Resource serialization (`serialize_item`, `serialize_item_with_options`, `serialize_custom_dto`) with `@context`, `@id`, `@type`, sparse fieldsets, property security redaction, and `max_depth` relation compaction.
- Hydra collections (`serialize_collection`, `serialize_collection_with_options`) with `hydra:member`, `hydra:totalItems`, query-preserving `hydra:view` (numbered, partial, and cursor pagination), and `hydra:search` `hydra:IriTemplate`.
- External and inline `@context` documents (`ContextMode`, `build_resource_context_document`, `build_hydra_link_header`).
- Hydra Entrypoint (`build_entrypoint`) and `hydra:ApiDocumentation` (`build_api_documentation`).
- Error responses (`serialize_error`) for `hydra:Error` and `ConstraintViolation`.

## Documentation and community

- [API documentation (`docs.rs/veyrheim-jsonld`)](https://docs.rs/veyrheim-jsonld)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0002: Content Negotiation and JSON-LD `@context`](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0002-content-negotiation-and-jsonld.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

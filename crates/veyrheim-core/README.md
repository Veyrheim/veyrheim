# `veyrheim-core`

[![crates.io](https://img.shields.io/crates/v/veyrheim-core.svg)](https://crates.io/crates/veyrheim-core)
[![docs.rs](https://docs.rs/veyrheim-core/badge.svg)](https://docs.rs/veyrheim-core)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

Transport- and persistence-agnostic core traits, compile-time metadata, filters, relations, pagination, validation, security, and lifecycle hooks for [Veyrheim](https://veyrheim.dev).

Most applications should depend on the [`veyrheim`](https://crates.io/crates/veyrheim) facade crate instead of importing `veyrheim-core` directly. Use `veyrheim-core` directly when writing reusable providers, processors, voters, filters, or library extensions that must stay free of HTTP server (`axum`) and database (`sea-orm`) dependencies.

## Installation

```toml
[dependencies]
veyrheim-core = "0.5"
```

## Feature flags

| Feature | Default | Description |
| --- | --- | --- |
| `auto-discovery` | no | Enables `DiscoveredResourceMeta` and `inventory`-backed compile-time resource metadata collection |

## Key modules

- `resource` and `metadata`: `ApiResource`, `ApiDto`, `ResourceMetadata`, `OperationMetadata`, `PropertyMetadata`, `SingleId`, and `UriVariables`.
- `state` and `registry`: `ItemProvider`, `CollectionProvider`, `Processor`, `ItemContext`, `CollectionContext`, `ProcessContext`, `Principal`, `StateRegistry`, and typed DTO adapters.
- `filter`, `pagination`, `patch`, and `relation`: typed filters (`SearchFilter`, `ExactFilter`, `RangeFilter`, `DateFilter`, `BooleanFilter`, `NumericFilter`, `ExistsFilter`, `CustomFilter`), `OrderSpec`, `Page<R>`, `PaginationInput`, `PatchField<T>`, `Iri<T>`, and `Embedded<T>`.
- `validation`, `security`, `hooks`, `error`, `enum_resource`, and `manifest`: `ValidateResource`, `ValidationContext`, `when_group`, `Authenticator`, `SecurityVoter`, `SecurityExpr`, `LifecycleHook`, `AsyncDispatchProcessor`, `ApiError`, `ConstraintViolation`, `EnumVariantResource`, and `AppManifest`.

## Documentation and community

- [API documentation (`docs.rs/veyrheim-core`)](https://docs.rs/veyrheim-core)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0001: Core Architecture](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0001-architecture.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).

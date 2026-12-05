# Changelog

All notable changes to Veyrheim are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Framework crates are released under `vX.Y.Z` tags. The `veyrheim` CLI binary is released independently under `cli-vX.Y.Z` tags.

## [Unreleased]

### Framework
- Compile-time `#[derive(ApiResource)]` macro with pure resource contracts, explicit `ItemProvider`, `CollectionProvider`, and `Processor` bindings, and compile-time filter and security validation.
- Content negotiation for JSON-LD, Hydra collections, Hydra error and constraint violation payloads, and OpenAPI 3.1 with Swagger UI, ReDoc, and Scalar mounts.
- Reusable `veyrheim-orm` query and pagination helpers, `veyrheim-cache` HTTP caching and IRI invalidation, and `veyrheim-test` HTTP test client and fakes.
- End-to-end `examples/bookstore` workspace example and Criterion HTTP overhead benchmarks.

### CLI
- `veyrheim` CLI (`veyrheim-cli`) with 41 commands across 7 groups, `AppManifest` inspection, interactive makers, SQL-first migrations, `serve` hot-reload dev server, and shell completions.
- Dual-tag release pipeline (`vX.Y.Z` for crates.io, `cli-vX.Y.Z` for cross-platform GitHub Release binaries and `scripts/install.sh`).

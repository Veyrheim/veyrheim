# Changelog

All notable changes to Veyrheim are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Framework crates are released under `vX.Y.Z` tags. The `veyrheim` CLI binary is released independently under `cli-vX.Y.Z` tags.

## [Unreleased]

### Framework
- Compile-time `#[api_resource]` macro with pure resource contracts, explicit `StateProvider` and `StateProcessor` bindings, and compile-time filter and security validation.
- Content negotiation for JSON-LD, Hydra collections, RFC 9457 Problem Details, and OpenAPI 3.1 with Swagger UI, ReDoc, and Scalar mounts.
- Reusable `veyrheim-orm` query and pagination helpers, `veyrheim-cache` HTTP caching and IRI invalidation, and `veyrheim-test` HTTP test client and fakes.
- End-to-end `examples/bookstore` workspace example and Criterion HTTP overhead benchmarks.

### CLI
- `veyrheim` CLI (`veyrheim-cli`) with `serve` hot-reload dev server, project and resource scaffolding, shell completions, and migration commands.
- Dual-tag release pipeline (`vX.Y.Z` for crates.io, `cli-vX.Y.Z` for cross-platform GitHub Release binaries and `scripts/install.sh`).

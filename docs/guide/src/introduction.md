# Introduction

**Veyrheim** is a compile-time **JSON-LD / Hydra** REST API framework for Rust (Edition 2024),
inspired by PHP [API Platform](https://api-platform.com/) (v4.2+).

Describe your public API resources with `#[derive(ApiResource)]`, implement explicit state
providers and processors for your data sources, and Veyrheim handles:

- Compile-time static resource metadata, typed read/write/patch DTOs, and exhaustive
  `{Resource}Filterable` enums.
- Strict JSON-LD + Hydra serialization (`@context`, `@id`, `@type`, `hydra:Collection`,
  `hydra:view`, `hydra:search`, `hydra:Error`, `ConstraintViolation`, `hydra:ApiDocumentation`,
  and Hydra Entrypoint).
- End-to-end HTTP request pipelines on Axum with RFC 9110 content negotiation, query parsing,
  `garde` validation, compile-time security expressions & voters, lifecycle hooks, Mercure
  real-time publishing, HTTP caching (`ETag`/`304`/`Cache-Tags`/Varnish purging), and OpenAPI 3.1
  + JSON Schema Draft 2020-12 + Swagger UI / ReDoc / Scalar documentation.
- Developer tooling: `veyrheim-test` (`ApiTestCase`-style in-process test client, schema
  assertions, and in-memory fakes), `veyrheim-cli` (`new`, `make:resource`, `generate:ts`), and
  Criterion benchmarks against raw Axum.

## Fixed Scope Decisions

1. **JSON-LD + Hydra is the only wire format.**
2. **API resources are never persistence entities.** Resources declare the API contract only — no
   database links and no object-mapper attributes.
3. **Data access is explicit, per operation.** State providers and processors own all persistence
   and mapping between storage models and API resources.

> **Project status:** All 6 roadmap phases (Phases 0–6) are implemented and verified end to end.
> See [`PARITY.md`](../../PARITY.md) for the complete API Platform v4.2+ feature parity matrix.

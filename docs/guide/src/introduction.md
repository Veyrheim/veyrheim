# Introduction

**Veyrheim** is a compile-time **JSON-LD / Hydra** REST API framework for Rust, inspired by PHP
[API Platform](https://api-platform.com/) (v4.2+).

Describe your public API resources with `#[derive(ApiResource)]`, implement explicit state
providers and processors for your data sources, and Veyrheim handles:

- Compile-time static resource metadata and typed read/write/patch DTOs.
- Strict JSON-LD + Hydra serialization (`@context`, `@id`, `@type`, `hydra:Collection`,
  `hydra:view`, `hydra:search`, `hydra:Error`, `hydra:ApiDocumentation`).
- End-to-end HTTP request pipelines on Axum with content negotiation, query parsing, validation,
  security, and OpenAPI 3.1 documentation.

## Fixed Scope Decisions

1. **JSON-LD + Hydra is the only wire format.**
2. **API resources are never persistence entities.** Resources declare the API contract only — no
   database links and no object-mapper attributes.
3. **Data access is explicit, per operation.** State providers and processors own all persistence
   and mapping between storage models and API resources.

> **Project status:** Phase 3 (Hydra & Docs) complete — Hydra Entrypoint (`/`), external
> `@context` endpoints (`/contexts/*`), `hydra:ApiDocumentation` (`/docs.jsonld`), RFC 8288 `Link`
> headers, operation overrides (`status`, `deprecated`, `sunset`), enriched OpenAPI 3.1, standalone
> JSON Schema Draft 2020-12 (`/schemas/*.json`), and built-in Swagger UI, ReDoc, and Scalar.
> See [`PARITY.md`](../../PARITY.md) for current milestone progress.

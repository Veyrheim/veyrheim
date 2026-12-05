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

> **Project status:** Phase 5 (Real-Time & Caching) complete — Mercure JSON-LD publishing
> decorator (`veyrheim-mercure`), HTTP caching (`ETag`, `Cache-Control`, `Vary`, `Last-Modified`,
> `Cache-Tags`, `304 Not Modified`), and Varnish/Souin & in-memory IRI cache purgers
> (`veyrheim-cache`).
> See [`PARITY.md`](../../PARITY.md) for current milestone progress.

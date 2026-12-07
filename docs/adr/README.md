# Architecture Decision Records

Every non-obvious architectural decision in **Veyrheim** is recorded here.

## Index

| ADR | Title | Status |
| --- | --- | --- |
| [0001](0001-architecture.md) | Core Architecture: Resource Contract, State Traits, Request Flows, and Registry | Accepted |
| [0002](0002-content-negotiation-and-jsonld.md) | JSON-LD Content Negotiation, `application/json` Alias, and `@context` Strategy | Accepted |
| [0003](0003-validation-crate.md) | Validation Engine Selection (`garde` vs `validator`) | Accepted |
| [0004](0004-data-layer.md) | Data Layer: Filters, `{Resource}Filterable`, Relations, Validation, Subresources, and `PUT` | Accepted |
| [0005](0005-extensibility-and-security.md) | Extensibility and Security Architecture | Accepted |
| [0006](0006-http-caching.md) | HTTP Caching and IRI Cache Invalidation Architecture | Accepted |
| [0007](0007-cli-console-and-migrations.md) | CLI console, `AppManifest` introspection, SQL migrations, and interactive makers | Accepted |
| [0008](0008-apidto-openapi-and-orm-handlers.md) | `ApiDto`, Customer-Ready OpenAPI 3.1 Customization, Generic ORM Handlers, and 3-File Resource Slices | Accepted |
| [0009](0009-workspace-crate-consolidation.md) | Workspace Crate Consolidation, Feature Isolation, and Cache Split | Accepted |
| [0010](0010-dx-autowiring-and-toml-config.md) | Ergonomic Attribute Macros, Interface-Tagged Autowiring, Module Discovery, and Declarative TOML `config/` | Accepted |

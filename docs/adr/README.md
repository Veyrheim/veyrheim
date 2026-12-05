# Architecture Decision Records

Every non-obvious architectural decision in **Veyrheim** is recorded here before implementation.
ADRs created in Phase 0 start with status `Proposed` and are promoted to `Accepted` once confirmed.

## Index

| ADR | Title | Status | Phase |
| --- | --- | --- | --- |
| [0001](0001-architecture.md) | Core Architecture: Resource Contract, State Traits, Request Flows, and Registry | Accepted | Phase 0 |
| [0002](0002-content-negotiation-and-jsonld.md) | JSON-LD Content Negotiation, `application/json` Alias, and `@context` Strategy | Accepted | Phase 0 |
| [0003](0003-validation-crate.md) | Validation Engine Selection (`garde` vs `validator`) | Accepted | Phase 0 |
| [0004](0004-phase2-data-layer.md) | Phase 2 Data Layer: Filters, `{Resource}Filterable`, Relations, Validation, Subresources, and `PUT` | Accepted | Phase 2 |
| [0005](0005-phase4-extensibility-and-security.md) | Phase 4 Extensibility & Security Architecture | Accepted | Phase 4 |
| [0006](0006-phase5-mercure-and-caching.md) | Phase 5 Real-Time Mercure Publishing & HTTP Caching Architecture | Accepted | Phase 5 |

## Planned ADRs (Later Phases)

- All architectural decisions through Phase 5 are recorded above.

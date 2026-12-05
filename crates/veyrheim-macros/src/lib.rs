//! Procedural macros for **Veyrheim**.
//!
//! This crate will provide `#[derive(ApiResource)]` and supporting attributes to generate:
//!
//! - Static compile-time `ResourceMetadata` descriptors.
//! - Typed per-group read, write, and merge-patch DTOs.
//! - Typed filter/order input structs and the `{Resource}Filterable` enum.
//! - Compile-time static assertions validating per-operation provider and processor declarations.
//! - Typed operation wiring hooks consumed by `veyrheim-axum`.
//!
//! # Design note
//!
//! This crate is intentionally kept thin: it parses and validates attributes with precise,
//! spanned compile errors (tested with `trybuild`), while delegating all runtime and domain logic
//! to `veyrheim-core`.
//!
//! Implementations begin in Phase 1; see `docs/adr/0001-architecture.md`.

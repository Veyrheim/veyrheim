# ADR 0003: Validation Engine Selection (`garde` vs `validator`)

- **Status:** Accepted (Phase 0)
- **Date:** 2026-12-05
- **Scope:** Validation library choice for `veyrheim-core` and user resources, error mapping to Hydra `ConstraintViolation`, and validation groups per operation.

---

## 1. Context

Veyrheim runs validation on resources after denormalization (and merge-patch application) and before invoking the state `Processor`. Validation failures produce `422 Unprocessable Entity` with a Hydra `ConstraintViolation` list containing `propertyPath` and `message` pairs.

Key requirements:
1. Declarative field rules (length, range, email, URL, regex/pattern, custom rules) with minimal boilerplate.
2. Support for `rust_decimal::Decimal` range validation (e.g. `Book::price: Decimal`).
3. Propagation of validation context (such as active operation validation groups) into nested/embedded structs.
4. Accurate `propertyPath` strings honoring serialized API field names (including camelCase converters and nested paths like `author.name` or `items[0].price`).
5. Active maintenance and Rust Edition 2024 compatibility.

---

## 2. Candidate Evaluation (Verified on crates.io, December 2026)

| Criterion | `garde` `0.23.0` | `validator` `0.21.0` |
| --- | --- | --- |
| **Latest stable & update date** | `0.23.0` (May 2026, MSRV 1.87) | `0.21.0` (July 2026, MSRV 1.88) |
| **Recent downloads** | ~3.2M | ~18.8M |
| **Nested context propagation** | **Yes.** `Validate::Context` propagates automatically through `#[garde(dive)]`. | **No.** Custom validation with `ValidateArgs` does not propagate to nested structs. |
| **Error path representation** | Flat iterator `Report::iter() -> (Path, Error)` directly yielding dotted/indexed paths (`a.b`, `items[0].price`). | Recursive nested `HashMap<Cow<'static, str>, ValidationErrorsKind>` requiring manual tree flattening. |
| **Field name overrides in errors** | **Yes.** `#[garde(rename("..."))]` overrides the emitted path segment. | **No.** Keys are always raw Rust field identifiers; serde/API renames are ignored. |
| **`rust_decimal::Decimal` ranges** | **Yes**, built-in `rust_decimal` feature implementing `rules::range::Bounds`. | **No** built-in `rust_decimal` feature; requires custom validator boilerplate. |
| **Cross-field & custom rules** | Arbitrary closures/expressions with `&self` and `&ctx` access (`#[garde(custom(...))]`). | Named function paths only (`#[validate(custom(function = "..."))]`). |
| **Unannotated fields** | Requires `#[garde(skip)]` unless `#[garde(allow_unvalidated)]` is placed on the struct. | Unannotated fields are skipped automatically. |
| **Built-in validation groups** | None natively (layered via `Context` + Veyrheim macro support). | None natively. |

---

## 3. Decision (Proposed)

**Select `garde` (`0.23.0`) as Veyrheim's default validation integration, wrapped behind a framework-owned `ValidateResource` trait in `veyrheim-core`.**

### Rationale

1. **Nested context propagation** is essential for passing operation-level validation groups (`ValidationContext { groups: &[&str] }`) into `Embedded<T>` resources and nested value objects.
2. **Flat `(Path, Error)` reports + `#[garde(rename(...))]`** map 1:1 onto Hydra `ConstraintViolation { propertyPath, message }` with accurate API-facing property names (camelCase / renamed fields).
3. **First-class `rust_decimal` support** handles monetary/decimal resource fields out of the box without custom workarounds.
4. **Thin abstraction boundary:** `veyrheim-core` defines:

```rust
pub struct ConstraintViolation {
    pub property_path: String,
    pub message: String,
}

pub struct ValidationContext<'a> {
    pub groups: &'a [&'static str],
}

pub trait ValidateResource {
    fn validate_resource(&self, ctx: &ValidationContext<'_>) -> Result<(), Vec<ConstraintViolation>>;
}
```

- Resources without validation rules get a default no-op implementation automatically (or opt in via `#[derive(garde::Validate)]` + `#[garde(allow_unvalidated)]`).
- `veyrheim-core` provides a clean adapter from `garde::Report` into `Vec<ConstraintViolation>` (and `ApiError::validation(...)`), keeping `garde` types out of `ApiError`'s public representation.
- In Phase 2, `#[derive(ApiResource)]` supports operation-level `validation_groups = ["create"]` and passes `ValidationContext` through the pipeline.

### Trade-off Acknowledged

- Users write `#[garde(...)]` instead of `#[validate(...)]` (note: the initial design sketch in the prompt used `#[validate(length(min = 1, max = 255))]` as an example).
- If `validator` familiarity is preferred over `garde`'s nested context / `rust_decimal` / path ergonomics, `ValidateResource` makes swapping the backing crate straightforward before Phase 2.

---

## 4. Consequences

- Clean, zero-boilerplate conversion from validation failures to Hydra `ConstraintViolation` lists.
- Nested `Embedded<T>` validation receives active validation groups automatically.
- `veyrheim-core` remains insulated from third-party validation error structs in its public API.

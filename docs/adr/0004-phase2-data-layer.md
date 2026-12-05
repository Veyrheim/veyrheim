# ADR 0004: Phase 2 Data Layer — Filters, `{Resource}Filterable`, Relations, Validation, Subresources, and `PUT`

- **Status:** Accepted (Phase 2)
- **Date:** 2026-12-05
- **Scope:** Typed filters and `{Resource}Filterable` exhaustive mapping, `Iri<T>` and `Embedded<T>` relations, `garde` validation with per-operation validation groups, subresources, name converters, named serialization groups, partial/cursor pagination, `hydra:search`, and `PUT`.

---

## 1. Typed Filters & `{Resource}Filterable`

### Problem

Query filtering and sorting must be:
1. Parsed and validated by the framework **before** the provider runs (`400 Bad Request` Hydra error on invalid syntax/types/unknown sort keys).
2. Exposed as strongly typed Rust values in `CollectionContext<R>` — never untyped `HashMap<String, Value>`.
3. Checked at compile time in providers so adding a new filterable/sortable field to a resource breaks compilation in every provider that fails to map it — **without** placing persistence/column metadata on the resource struct.

### Decision

`#[derive(ApiResource)]` scans every field with `filter(...)` or `sortable`, plus struct-level `related_filter(...)` declarations, and generates:

1. **`pub enum {Resource}Filterable`** (`Copy + Clone + Eq + Hash + Debug`) with one variant per filterable/sortable property (including related paths such as `author.name` → `AuthorName`).
2. **`pub struct {Resource}Filters`** (`Default + Clone + Debug`) holding typed `Option<...>` fields for every declared filter (plus custom `Filter` trait fields), implementing `veyrheim_core::ResourceFilters`:
   - `parse_query(&QueryParams) -> Result<Self, ApiError>`
   - `entries(&self) -> Vec<(Self::Filterable, FilterCondition)>`
3. **`OrderSpec<{Resource}Filterable>`** parsing `?order[field]=asc|desc` and falling back to `#[api(order(...))]`.

In `veyrheim-seaorm`, `SeaOrmQueryExt` exposes:

```rust,ignore
entity::book::Entity::find()
    .apply_filters(ctx.filters(), book_column)
    .apply_order(ctx.order(), book_column)
```

where `book_column` accepts `Fn(R::Filterable) -> C` for any `C: sea_orm::IntoSimpleExpr`. Single-table providers return `entity::book::Column` directly; joined queries return `sea_orm::sea_query::SimpleExpr` (covering columns across joined entities). Because Rust enforces exhaustive `match` on `{Resource}Filterable`, adding a filter without handling it is a compile error.

### Supported Filter Kinds

| Filter | Attribute syntax | Query syntax |
| --- | --- | --- |
| Search | `filter(search = "exact" \| "partial" \| "start" \| "end" \| "word_start", case_insensitive)` or `filter(exact)` | `?title=Dune`, `?title[]=A&title[]=B` |
| Order | `sortable` + `#[api(order(title = "asc"))]` | `?order[title]=desc` |
| Range | `filter(range)` | `?price[gt]=10`, `[gte]`, `[lt]`, `[lte]`, `[between]=10..50` |
| Date | `filter(date)` (optional `nulls = "exclude" \| "include_before" \| "include_after"`) | `?published_at[before]=...`, `[strictly_before]`, `[after]`, `[strictly_after]` |
| Boolean | `filter(boolean)` | `?active=true\|false\|1\|0` |
| Numeric | `filter(numeric)` | `?year=1965`, `?year[]=1965&year[]=1951` |
| Exists | `filter(exists)` | `?exists[summary]=true\|false` |
| Property (sparse fieldsets) | `#[api(property_filter)]` | `?properties[]=title&properties[]=price` |
| Related property | `#[api(related_filter(path = "author.name", ...))]` | `?author.name=Frank` |
| Custom filter | `#[api(custom_filter(name = "...", filter = MyFilter))]` implementing `CustomFilter` | Custom params declared on `CustomFilter::query_parameters()` |

---

## 2. Relations: `Iri<T>` and `Embedded<T>`

### `Iri<T: ApiResource>`

- Wraps `T::Id` with `PhantomData<fn() -> T>`.
- **Serialization:** always emits the canonical IRI string produced by `T::iri_from_id(&id)` (e.g. `"/authors/019..."`).
- **Deserialization:** parses the incoming JSON string against `T::METADATA.base_path` (`"{base_path}/{segment}"`) and parses `segment` via `T::Id::parse_id`. Malformed IRIs or foreign resource IRIs (e.g. `"/books/..."` where `Iri<Author>` is expected) fail immediately during denormalization with `400 Bad Request`.
- **Existence checks:** never performed automatically by the framework; processors verify existence against their store (using `veyrheim_seaorm::ensure_iri_exists` for SQL, returning `422 ConstraintViolation` on the field when absent).

### `Embedded<T: ApiResource>`

- Enum with two explicit states:
  - `Embedded::Loaded(Box<T>)` — serialized inline as a JSON-LD object (`@id`, `@type`, read properties).
  - `Embedded::Reference(Iri<T>)` — serialized as an IRI string `"/authors/..."`.
- **Max-depth control:** `veyrheim-jsonld` traverses serialized JSON-LD payloads and compacts any nested object containing `@id` that exceeds the configured `max_depth` into its `@id` IRI string.
- Loading embedded relations remains strictly the provider's responsibility (no hidden N+1 queries).

---

## 3. Validation & Validation Groups (`garde`)

Following [ADR 0003](0003-validation-crate.md), `veyrheim-core` defines:

- Lifetime-free `ValidationContext` (`Copy`, carrying `groups: &'static [&'static str]`, compatible with `#[garde(context(ValidationContext))]` because `garde` requires non-generic context types).
- `ValidateResource::validate_resource(&self, ctx: &ValidationContext) -> Result<(), Vec<ConstraintViolation>>`.
- `report_to_violations(report: garde::Report, metadata: &ResourceMetadata)` converting `(garde::Path, garde::Error)` pairs into Hydra `ConstraintViolation`s and remapping Rust field names to serialized names (`camelCase` when a name converter is active).
- `#[derive(ApiResource)]` detects `#[garde(...)]` / `#[api(validate)]` and wires `ValidateResource` automatically, while defaulting to a no-op impl for structs without validation rules.
- `veyrheim-axum` runs `validate_resource` after denormalization / merge-patch and **before** `Processor::process` on `POST`, `PUT`, and `PATCH`, returning `422 Unprocessable Entity` with a Hydra `ConstraintViolation` body.

---

## 4. Subresources, `PUT`, Name Converters, Groups & Pagination Modes

- **Subresources:** declared on the child resource via `subresource(path = "/authors/{author_id}/books", uri_variables(author_id: Uuid), provider = AuthorBooksProvider)`. The macro generates a typed `{Resource}{Name}UriVariables` struct, validates `CollectionProvider<Child, Vars>` at compile time, extracts and validates every path segment (`400` on invalid value), and passes typed variables via `CollectionContext::uri_variables()`.
- **`PUT`:** requires both `provider` and `processor`. Loads `previous_data` (`404` if missing), deserializes `WriteDto` (all required writable fields), replaces writable fields while preserving non-writable fields (`id`, timestamps, etc.), validates, and invokes `Processor::process` with `ctx.previous_data()`.
- **Name converters:** `#[api(name_converter = "camel_case" | "snake_case")]` applied uniformly to DTO `#[serde(rename = "...")]`, `PropertyMetadata::serialized_name`, query parameter names, `PatchField` errors, OpenAPI schemas, and validation `propertyPath`.
- **Named serialization groups:** field-level `#[api(groups(read = [...], write = [...]))]` and operation-level `normalization_groups = [...]` / `denormalization_groups = [...]` generate dedicated typed DTO structs per operation group set.
- **Pagination modes:** `pagination(partial = true)` (no `COUNT(*)` query; `veyrheim-seaorm` fetches `limit + 1` to compute `has_next`) and `pagination(cursor = true)` (keyset cursor via `?cursor=...`, opaque URL-safe cursor tokens).
- **`hydra:view` & `hydra:search`:** `hydra:view` preserves all active query parameters across pagination links; `hydra:search` emits a `hydra:IriTemplate` built from compile-time filter, sort, and property-filter metadata.

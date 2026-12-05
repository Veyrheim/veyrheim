# ADR 0001: Core Architecture — Resource Contract, State Traits, Request Flows, and Registry

- **Status:** Accepted (Phase 0)
- **Date:** 2026-12-05
- **Scope:** Workspace crate boundaries, `#[derive(ApiResource)]` contract & metadata, `ItemProvider` / `CollectionProvider` / `Processor` traits, async trait shape, typed contexts, HTTP request pipelines, provider/processor registry, filtering, and relations.

---

## 1. Context & Fixed Scope Decisions

Veyrheim is a Rust REST API framework inspired by PHP **API Platform** (v4.2+), generating JSON-LD / Hydra APIs and OpenAPI 3.1 documentation from compile-time resource declarations.

Three architectural invariants are fixed and non-negotiable:

1. **JSON-LD + Hydra is the only wire format.** No JSON:API, HAL, plain JSON, CSV, XML, YAML, GraphQL, or gRPC.
2. **API resources are never persistence entities.** A resource struct describes the public API contract only. It contains zero database, ORM, or object-mapper attributes.
3. **Data access is explicit, per operation.** Every operation declares its state provider (reads) and/or state processor (writes). Providers and processors own all persistence, external I/O, and mapping between storage models and API resources.

---

## 2. Crate Layout & Dependency Boundaries

`veyrheim-core` must remain completely independent of HTTP servers (`axum`) and persistence libraries (`sea-orm`) so Veyrheim works with SQL, HTTP backends, in-memory stores, files, or alternative transports.

```text
                    ┌──────────────────┐
                    │    veyrheim      │  (facade + feature flags)
                    └────────┬─────────┘
        ┌──────────┬─────────┼──────────┬───────────┬────────────┐
        ▼          ▼         ▼          ▼           ▼            ▼
  veyrheim-axum  openapi  seaorm    mercure      cache      veyrheim-test
     │    │         │        │         │           │          │   │   │
     │    ▼         ▼        │         ▼           │          │   │   │
     │  veyrheim-jsonld ◄────┴─────────┘           │          │   │   │
     │         │                                   │          │   │   │
     └────┬────┴───────────────────────────────────┴──────────┴───┘   │
          ▼                                                           ▼
    veyrheim-core  (no axum, no sea-orm, no http)            veyrheim-macros
```

- **`veyrheim-core`**: Pure metadata types, `ApiResource`, `ItemProvider`, `CollectionProvider`, `Processor`, typed contexts, `Page<R>`, `Iri<T>`, `Embedded<T>`, `PatchField<T>`, filter/order primitives, `ApiError`, and validation traits.
- **`veyrheim-macros`**: Thin `proc-macro` crate (`syn 3`, `quote`, `proc-macro2`, `darling 0.24`). Parses and validates attributes with precise, spanned errors (verified with `trybuild`) and generates code referencing `veyrheim-core`.
- **`veyrheim-jsonld`**: Pure JSON-LD / Hydra serializer, deserializer, `@context` generator, Hydra collections/views/search, entrypoint, and `hydra:ApiDocumentation`. No `axum`, no `sea-orm`.
- **`veyrheim-openapi`**: Builds OpenAPI 3.1 + JSON-LD-flavored JSON Schema from `ResourceMetadata` using `utoipa 6`.
- **`veyrheim-axum`**: `App` builder, provider/processor registry, Axum 0.8 router wiring, content negotiation, extractors, and end-to-end request pipelines.
- **`veyrheim-seaorm`**: Reusable helpers (`apply_filters`, `apply_order`, `paginate`, `find_by_uri_variables`, IRI helpers, `DbErr -> ApiError`) depending only on `veyrheim-core` and `sea-orm 2`.
- **`veyrheim-mercure`**: Real-time JSON-LD publishing implemented as a `Processor` decorator.
- **`veyrheim-cache`**: HTTP caching (`ETag`, `Last-Modified`, `Cache-Control`, `Vary`) and IRI-based invalidation.
- **`veyrheim-test`**: In-process HTTP test client, JSON-LD/Hydra assertions, and in-memory provider/processor fakes.
- **`veyrheim-cli`**: Project scaffolding, `make:resource` (resource + provider/processor skeletons), and TypeScript client generation.

---

## 3. Resource Contract & Compile-Time Metadata

### 3.1 `#[derive(ApiResource)]` Surface

A resource struct is annotated with `#[api(...)]` at the type and field levels:

```rust
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(title = "asc"),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,

    #[api(read, write, filter(search = "partial"), sortable, iri = "https://schema.org/name")]
    pub title: String,

    #[api(read, write, filter(range))]
    pub price: Decimal,

    #[api(read, write, filter(exact))]
    pub author: Iri<Author>,

    #[api(read, filter(date), sortable)]
    pub published_at: DateTime<Utc>,
}
```

### 3.2 Compile-Time Operation Rules & Static Assertions

`#[derive(ApiResource)]` validates every operation at compile time with spanned `syn::Error` diagnostics:

| Operation | Provider | Processor | Compile-time checks |
| --- | --- | --- | --- |
| `get` | **Required** | Forbidden | Emits static assertion `P: ItemProvider<R, V>` |
| `get_collection` | **Required** | Forbidden | Emits static assertion `P: CollectionProvider<R, V>` |
| `post` | Forbidden | **Required** | Emits static assertion `Pr: Processor<R, In, Out, V>` |
| `put` | **Required** | **Required** | Asserts both `ItemProvider` and `Processor` |
| `patch` | **Required** | **Required** | Asserts both `ItemProvider` and `Processor` |
| `delete` | **Required** | **Required** | Asserts both `ItemProvider` and `Processor` |
| `custom(...)` | Optional | Optional | Requires explicit HTTP method + URI template; asserts declared traits |

Resource-level `provider = ...` / `processor = ...` shorthand (Phase 4) supplies defaults only for operations that require that role and omit an explicit override; operation-level declarations always win.

To guarantee readable compiler errors when a wrong type is passed (e.g., passing a `CollectionProvider` to `get`), the macro generates targeted helper assertions:

```rust
const _: fn() = || {
    fn assert_item_provider<R: ApiResource, V, P: ItemProvider<R, V>>() {}
    assert_item_provider::<Book, <Book as ApiResource>::UriVariables, BookItemProvider>();
};
```

### 3.3 Static `ResourceMetadata` Representation

Because Rust has no runtime reflection, `#[derive(ApiResource)]` emits a `const` / `static ResourceMetadata` structure made strictly of `'static` slices and literals (zero heap allocations):

```rust
pub struct ResourceMetadata {
    pub short_name: &'static str,
    pub rust_type_name: &'static str,
    pub base_path: &'static str,
    pub jsonld_types: &'static [&'static str],
    pub description: Option<&'static str>,
    pub properties: &'static [PropertyMetadata],
    pub operations: &'static [OperationMetadata],
    pub pagination: PaginationConfig,
    pub default_order: &'static [(&'static str, SortDirection)],
    pub security: Option<&'static str>,
}
```

- `PropertyMetadata` captures Rust field name, serialized JSON name (after name converter), JSON Schema primitive/ref type, optional JSON-LD property IRI, read/write flags & groups, identifier/required/nullable flags, filter specs, sortable flag, relation metadata (`None` / `Iri { target_short_name, target_uri_template }` / `Embedded { target_short_name, max_depth }`), and optional property-level security rule.
- `OperationMetadata` captures operation name, kind (`Get`, `GetCollection`, `Post`, `Put`, `Patch`, `Delete`, `Custom`), HTTP method, URI template (e.g. `"/books/{id}"`), default HTTP status code, provider/processor type names, input/output metadata, pagination overrides, security rules, validation groups, deprecation flag, and optional `Sunset` header.

`veyrheim-jsonld`, `veyrheim-openapi`, and `veyrheim-axum` all consume `&'static ResourceMetadata` directly — there is a single source of truth.

### 3.4 Generated Typed DTOs & RFC 7396 `PatchField<T>`

To avoid runtime `serde_json::Value` surgery for serialization groups and partial updates, `#[derive(ApiResource)]` generates typed DTO structs:

1. **Read DTOs** (e.g. `BookRead`, plus per-group DTOs when custom `groups(...)` are declared): contain only readable fields in the active normalization group(s), with `#[serde(rename = "...")]` honoring the configured name converter.
2. **Write DTOs** (e.g. `BookWrite` for `POST` and `PUT`): contain only writable fields in the active denormalization group(s). Non-writable fields are populated from `Default::default()` (or field-level defaults) on `POST` and preserved from `previous_data` on `PUT`.
3. **Merge-Patch DTOs** (e.g. `BookPatch` for `PATCH` with `application/merge-patch+json`): wraps every writable field in `PatchField<T>` with `#[serde(default)]`:

```rust
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum PatchField<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}
```

This cleanly models RFC 7396 three-state semantics with full static typing:
- Field omitted → `PatchField::Absent` → retain value from `previous_data`.
- Field set to `null` → `PatchField::Null` → set `Option<U>` to `None`, or fail with `400 Bad Request` / `422` if the target field is non-nullable.
- Field set to value → `PatchField::Value(v)` → overwrite target field.

When an operation declares `input = CustomInput` or `output = CustomOutput` (Phase 4), those explicit types replace the generated DTOs for that operation, and the processor receives `CustomInput` / returns `Option<CustomOutput>`.

### 3.5 `ApiResource` Trait

```rust
pub trait ApiResource: Sized + Send + Sync + 'static {
    type Id: ResourceId;
    type UriVariables: UriVariables;
    type Filterable: FilterableProperty;
    type Filters: ResourceFilters;
    type Order: ResourceOrder;
    type ReadDto: Serialize + Send;
    type WriteDto: DeserializeOwned + Send;
    type PatchDto: DeserializeOwned + Send;

    const METADATA: &'static ResourceMetadata;

    fn id(&self) -> &Self::Id;
    fn iri(&self) -> String {
        Self::iri_from_id(self.id())
    }
    fn iri_from_id(id: &Self::Id) -> String;

    fn to_read_dto(&self) -> Self::ReadDto;
    fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError>;
    fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError>;
    fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError>;
}
```

*(Exact method signatures for group-specific DTOs, property security filtering, and custom input/output operations will expand additively in Phases 2–4 without breaking the core contract.)*

---

## 4. State Provider & Processor Traits, Async Shape, and Typed Contexts

### 4.1 Trait Signatures

Default type parameters preserve clean Phase 1 ergonomics (`impl ItemProvider<Book>`, `impl Processor<Book>`) while supporting subresource URI variables (`V`) and custom DTOs (`Input`, `Output`) without breaking changes in Phases 2 and 4:

```rust
pub trait ItemProvider<R: ApiResource, V = R::UriVariables>: Send + Sync + 'static {
    fn provide(
        &self,
        ctx: &ItemContext<R, V>,
    ) -> impl Future<Output = Result<Option<R>, ApiError>> + Send;
}

pub trait CollectionProvider<R: ApiResource, V = ()>: Send + Sync + 'static {
    fn provide(
        &self,
        ctx: &CollectionContext<R, V>,
    ) -> impl Future<Output = Result<Page<R>, ApiError>> + Send;
}

pub trait Processor<R: ApiResource, Input = R, Output = R, V = R::UriVariables>:
    Send + Sync + 'static
{
    fn process(
        &self,
        data: Input,
        ctx: &ProcessContext<R, V>,
    ) -> impl Future<Output = Result<Option<Output>, ApiError>> + Send;
}
```

Return semantics:
- `ItemProvider`: `Ok(Some(r))` → found; `Ok(None)` → HTTP `404 Not Found`.
- `CollectionProvider`: `Ok(Page<R>)` → serialized as `hydra:Collection`.
- `Processor`: `Ok(Some(out))` → serialized with operation status (`201` on POST, `200` on PUT/PATCH); `Ok(None)` → HTTP `204 No Content`.

### 4.2 Decision: Async Trait Shape (Open Question #1)

We considered three options for async methods on `ItemProvider`, `CollectionProvider`, and `Processor`:

| Option | Public signature | User `impl` syntax | `dyn`-compatible directly? | Runtime cost |
| --- | --- | --- | --- | --- |
| **A (Recommended): Native RPITIT (`impl Future + Send`) + internal erasure bridge** | `fn provide(...) -> impl Future<Output = ...> + Send` | Plain `async fn provide(...)` (no proc macro) | No on public trait; bridged via internal `ErasedItemProvider` returning `Pin<Box<dyn Future + Send + '_>>` | Zero-cost for static composition & direct dispatch; boxed only across dynamic decorator boundaries |
| **B: `#[async_trait]` / `BoxFuture` on public trait** | `fn provide(...) -> Pin<Box<dyn Future<...> + Send + '_>>` | Requires `#[async_trait]` on every `impl` or manual `Box::pin(async move { ... })` | Yes | Box allocation on every call + macro dependency |
| **C: `trait_variant` dual traits (`Local` + `Send`)** | Generates two traits per interface | Plain `async fn` | No | Extra trait surface area; Axum already mandates `Send` |

**Recommendation: Option A.** In Rust Edition 2024 (MSRV 1.94), an `impl` block may write a plain `async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError>` to satisfy a trait method declared with `-> impl Future<Output = ...> + Send`, with the compiler enforcing `Send` at the implementation site. Static decorators (e.g., `struct MercureProcessor<P> { inner: P }`) compose with zero boxing, while an internal sealed `ErasedItemProvider` / `ErasedCollectionProvider` / `ErasedProcessor` adapter with blanket `impl` handles runtime registry storage and dynamic `.decorate_*()` layers cleanly.

### 4.3 Typed Contexts & `Page<R>`

Contexts are strongly typed per resource; untyped `HashMap<String, Value>` maps are never used for framework inputs:

- **`ItemContext<R, V = R::UriVariables>`**:
  - `id(&self) -> &R::Id` (convenience method when `V = R::UriVariables`)
  - `uri_variables(&self) -> &V`
  - `operation(&self) -> &'static OperationMetadata`
  - `user(&self) -> Option<&Principal>` (plus typed `user_as::<U>()` in Phase 4)
- **`CollectionContext<R, V = ()>`**:
  - `uri_variables(&self) -> &V`
  - `filters(&self) -> &R::Filters`
  - `order(&self) -> &R::Order`
  - `pagination(&self) -> &PaginationInput`
  - `operation(&self) -> &'static OperationMetadata`
  - `user(&self) -> Option<&Principal>`
- **`ProcessContext<R, V = R::UriVariables>`**:
  - `uri_variables(&self) -> &V`
  - `previous_data(&self) -> Option<&R>` (`None` on `POST`, `Some(&loaded)` on `PUT` / `PATCH` / `DELETE`)
  - `operation(&self) -> &'static OperationMetadata`
  - `user(&self) -> Option<&Principal>`

**`Page<R>`** supports all three pagination modes in a single type:

```rust
pub struct Page<R> {
    pub items: Vec<R>,
    pub mode: PageMode,
}

pub enum PageMode {
    /// Standard numbered pagination with a known total item count.
    Numbered { page: u64, items_per_page: u64, total_items: u64 },
    /// Partial pagination without executing a COUNT query.
    Partial { page: u64, items_per_page: u64, has_next: bool },
    /// Cursor-based pagination.
    Cursor {
        items_per_page: u64,
        next_cursor: Option<String>,
        prev_cursor: Option<String>,
        total_items: Option<u64>,
    },
}
```

---

## 5. HTTP Request Flows & Error Contract

The framework owns the entire HTTP lifecycle. Providers and processors never parse query parameters, never run validation, never negotiate media types, and never serialize JSON-LD.

### 5.1 Common Middleware / Pre-Flight

1. **Content negotiation**: validate `Accept` (`406 Not Acceptable`) and `Content-Type` on `POST`/`PUT`/`PATCH` (`415 Unsupported Media Type`) — see [ADR 0002](0002-content-negotiation-and-jsonld.md).
2. **Authentication**: pluggable `Authenticator` extracts `Option<Principal>` into the request context.
3. **Response headers**: `Content-Type: application/ld+json; charset=utf-8` on JSON-LD bodies; Hydra `Link` header pointing to `/docs.jsonld` (Phase 3); `Deprecation` / `Sunset` headers when configured on the operation.

### 5.2 Per-Operation Pipelines

1. **`GET` Item (`/{path}/{id}`)**
   `parse URI variables (400)` → `pre-read security (401/403)` → `ItemProvider::provide` → `None => 404` → `post-read security with object (401/403)` → `to_read_dto (property security + sparse fields)` → `JSON-LD 200 OK`.

2. **`GET` Collection (`/{path}`)**
   `parse URI variables (400)` → `parse & validate filters, order, pagination into typed structs (400 Hydra error BEFORE provider is called)` → `security (401/403)` → `CollectionProvider::provide` → `JSON-LD hydra:Collection (hydra:member, hydra:totalItems, hydra:view, hydra:search) 200 OK`.

3. **`POST` (`/{path}`)**
   `parse URI variables (400)` → `security (401/403)` → `deserialize WriteDto / Input + route-validate Iri<T> fields (400)` → `build resource R (non-writable fields from Default)` → `validate with operation groups (422 ConstraintViolationList)` → `security_post_denormalize (401/403)` → `Processor::process(data, &ctx)` → `Some(out) => 201 Created + Location + Content-Location + JSON-LD | None => 204 No Content`.

4. **`PUT` (`/{path}/{id}`)**
   `parse URI variables (400)` → `ItemProvider::provide` → `None => 404` (snapshot `previous_data`) → `security with previous_data (401/403)` → `deserialize WriteDto + route-validate Iri<T> (400)` → `replace all writable fields on clone of previous_data (preserving non-writable fields)` → `validate (422)` → `security_post_denormalize (object + previous_data)` → `Processor::process(updated, &ctx)` → `Some(out) => 200 OK + JSON-LD | None => 204 No Content`.

5. **`PATCH` (`/{path}/{id}`, `application/merge-patch+json`)**
   Identical to `PUT`, except deserializes `PatchDto` (`PatchField<T>`) and applies RFC 7396 merge semantics onto a clone of `previous_data` before validating and invoking `Processor::process`.

6. **`DELETE` (`/{path}/{id}`)**
   `parse URI variables (400)` → `ItemProvider::provide` → `None => 404` → `security with loaded resource (401/403)` → `Processor::process(loaded, &ctx)` (with `previous_data = Some(&loaded)`) → `204 No Content` (or custom status if configured and `Some(out)` returned).

### 5.3 Error Representation

All errors convert into `veyrheim_core::ApiError` and serialize as a JSON-LD Hydra error carrying RFC 9457 Problem Details fields:

```json
{
  "@context": "/contexts/Error",
  "@id": "/errors/422",
  "@type": "ConstraintViolation",
  "title": "An error occurred",
  "detail": "title: length is lower than 1",
  "status": 422,
  "type": "/validation_errors/constraint_violation",
  "violations": [
    {
      "propertyPath": "title",
      "message": "length is lower than 1"
    }
  ]
}
```

Standard non-validation errors use `"@type": "hydra:Error"` with `title`, `detail`, `status`, and `type`. Providers and processors can return domain-specific `ApiError` values with custom HTTP status codes (e.g. `409 Conflict`, `422`, `400`).

---

## 6. Provider & Processor Registry Design (Open Question #2)

Providers and processors are concrete instances holding their own dependencies (database pools, HTTP clients, configuration). They are registered on `App`:

```rust
let app = veyrheim::App::new()
    .provider(BookItemProvider::new(db.clone()))
    .provider(BookCollectionProvider::new(db.clone()))
    .processor(CreateBookProcessor::new(db.clone()))
    .resource::<Book>()
    .build()?
    .into_router();
```

### 6.1 Options Considered

1. **Option A (Recommended): Typed `TypeId` registry resolved & frozen at `App::build()`**
   - `.provider(instance)` / `.processor(instance)` stores `Arc<T>` keyed by `TypeId::of::<T>()`.
   - Because instances are keyed by concrete `TypeId`, a single struct implementing both `ItemProvider<Book>` and `CollectionProvider<Book>` (or shared across `get`, `patch`, and `delete`) only needs to be registered once.
   - `.resource::<Book>()` records operation factories generated by `#[derive(ApiResource)]`. Each factory declares the exact `(TypeId, type_name, resource_name, operation_name, role)` bindings it needs.
   - At `App::build()`:
     1. Every binding is checked against the registry. If any are missing, `build()` collects **all** missing bindings and returns `Err(BuildError::MissingBindings(...))` with an actionable error naming the resource, operation, trait role, concrete type name, and registration method.
     2. Registered decorators (Phase 4) wrap the resolved `Arc<dyn Erased*>` in registration order.
     3. Each operation's Axum handler closes directly over its resolved `Arc<...>` handle.
   - **Zero `HashMap` or `TypeId` lookups happen on the HTTP request hot path.**
   - Fully compatible with optional `inventory`-based resource auto-discovery and runtime test overrides.

2. **Option B: Type-state / HList generics (`App<Cons<P1, Cons<P2, Nil>>>`)**
   - Missing `.provider(...)` becomes a compile-time error via recursive trait bounds `P: Has<BookItemProvider>`.
   - **Rejected as default**: produces deeply unreadable rustc errors as resource counts grow, increases compile times quadratically, enforces strict registration order (providers before resources), breaks conditional/runtime test wiring, and is fundamentally incompatible with `inventory` auto-discovery.

3. **Option C: Axum `FromRef<S>` state struct**
   - User builds an `AppState` struct implementing `FromRef<AppState> for BookItemProvider`, etc.
   - **Rejected as primary API**: forces boilerplate god-structs and `Clone` on every provider/processor, diverges from API Platform's ergonomic `.provider(...)` registration, and complicates per-operation decoration. (An optional bridge allowing custom Axum state alongside Veyrheim remains straightforward to add if needed.)

### 6.2 Decoration Model (Phase 4 & Phase 5)

Decoration must work without editing the resource declaration:

- **Static decoration**: wrap any provider/processor struct before registration (e.g. `.processor(MercureProcessor::new(CreateBookProcessor { db }, hub))` if declared as that type, or wrap via decorator).
- **Dynamic per-operation decoration**: `app.decorate_processor::<CreateBookProcessor, Book, _>(|inner| MercureProcessor::new(inner, hub.clone()))` intercepts the resolution step in `App::build()`, wrapping the erased `Arc<dyn ErasedProcessor<Book>>` without changing `#[api(operations(post(processor = CreateBookProcessor)))]`.

---

## 7. Filtering, `{Resource}Filterable`, and Relations

### 7.1 Exhaustive Property-to-Column Mapping

To prevent persistence details from leaking onto resources while preserving compile-time safety when filters are added or renamed:

- `#[derive(ApiResource)]` generates `pub enum {Resource}Filterable` with one variant per `filter(...)` or `sortable` field (plus related-property filters like `AuthorName` in Phase 2).
- `veyrheim-core` defines `FilterSet` / `OrderSpec` iterators yielding `(R::Filterable, FilterValue)` and `(R::Filterable, SortDirection)`.
- Providers pass a mapping function `fn(BookFilterable) -> entity::book::Column` using an exhaustive `match`. Adding `filter(...)` or `sortable` to a new field on `Book` immediately breaks compilation in every provider until that column is explicitly mapped.
- Non-SQL providers (HTTP APIs, in-memory stores) match on the exact same `{Resource}Filterable` enum.

### 7.2 Relations: `Iri<T>` and `Embedded<T>`

- **`Iri<T: ApiResource>`**:
  - Wraps `T::Id`.
  - Serializes as the canonical IRI string produced by `T::iri_from_id(&id)` (e.g., `"/authors/42"`).
  - Deserializes from a JSON string by matching `T::METADATA`'s item URI template and parsing `T::Id`. Malformed IRIs or IRIs belonging to another resource (e.g., `"/books/42"` for `Iri<Author>`) fail immediately during denormalization with `400 Bad Request`.
  - Does **not** query any database to verify existence; processors validate existence using their store (assisted by `veyrheim-seaorm` helpers).
- **`Embedded<T: ApiResource>`**:
  - Represents an inline nested resource (or an IRI fallback when serialization exceeds configured `max_depth`).
  - Loading embedded data is strictly the provider's responsibility; the framework never issues hidden N+1 queries.

---

## 8. Security & Extensibility Preview (Phase 4)

A dedicated ADR will be written before Phase 4 for security expressions. Two candidate models (plus a hybrid) are flagged early for feedback:

1. **Mini expression DSL** (e.g. `security = "is_granted('ROLE_ADMIN') or object.owner_id == user.id"`), parsed & validated at compile time / startup — closest to API Platform DX.
2. **Typed Rust authorizer functions / `Voter<R>` traits** (e.g. `security = is_admin_or_owner`) — 100% rustc type-checked with zero DSL semantics.
3. **Hybrid**: small compile-time-parsed DSL for role/common checks (`is_granted(ROLE_USER)`) combined with typed `Voter<R>` / function references for object-level rules.

---

## 9. Toolchain, MSRV, and Dependency Baseline

Verified against crates.io on **2026-12-05**:

- **Rust Edition:** `2024`
- **Workspace MSRV:** `1.94` (governed by `sea-orm 2.0.4`, which specifies `rust-version = "1.94.0"`; all non-SeaORM crates require `<= 1.89`)
- **Core Stack:**
  - Runtime & HTTP: `tokio 1.54.1`, `axum 0.8.9`, `tower 0.5.3`, `tower-http 0.7.1`, `http 1.6.0`
  - Serialization: `serde 1.0.229`, `serde_json 1.0.154`
  - Proc-macros: `syn 3.0.10`, `quote 1.0.47`, `proc-macro2 1.0.107`, `darling 0.24.1`
  - OpenAPI: `utoipa 6.0.0`, `utoipa-swagger-ui 10.0.2` (`vendored`), `utoipa-redoc 7.0.0`, `utoipa-scalar 0.4.0`
  - Persistence helpers (isolated to `veyrheim-seaorm` & examples): `sea-orm 2.0.4`
  - Validation: `garde 0.23.0` (provisional — see [ADR 0003](0003-validation-crate.md))
  - Diagnostics & testing: `thiserror 2.0.21`, `tracing 0.1.44`, `trybuild 1.0.126`, `insta 1.49.0`, `inventory 0.3.25` (optional)
- **No object-mapper crate** is included anywhere in the framework.

---

## 10. Consequences

- **Positive:** Strict separation of API contract vs persistence; zero runtime reflection; readable compile-time errors for bad attributes, missing operation roles, wrong trait impls, and unhandled filter columns; zero-overhead hot path after `App::build()`; easy testing with in-memory fakes.
- **Trade-offs:** Missing `.provider(...)` registrations fail at startup (`App::build()`) rather than compile time (unless Option B is selected); users write explicit mapping functions instead of implicit ORM annotations (intentional by design).

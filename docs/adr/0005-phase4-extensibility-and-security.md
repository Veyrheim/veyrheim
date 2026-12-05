# ADR 0005 — Phase 4 Extensibility & Security Architecture

- **Status:** Accepted
- **Date:** 2026-12-05
- **Phase:** Phase 4 (Extensibility & Security)

## Context

Phase 4 introduces Veyrheim's extensibility and security layers:

1. Per-resource, per-operation, and per-property security rules (`security`, `security_post_denormalize`, `security_message`).
2. Custom authorization voters (`SecurityVoter`) and pluggable authentication (`Authenticator`).
3. Provider/processor decoration without modifying resource declarations.
4. Lifecycle hooks (`PreRead`, `PostRead`, `PreDeserialize`, `PreValidate`, `PreProcess`, `PostProcess`).
5. Resource-level `provider`/`processor` shorthand, custom operations, per-operation `input`/`output` DTOs, enum resources, async message-queue dispatch (`messenger`), and optional `inventory`-based resource auto-discovery.

We must design these features while preserving Veyrheim's fixed architectural pillars:
- JSON-LD + Hydra is the sole wire format.
- Resources remain pure API contracts with zero persistence attributes.
- Zero runtime reflection on the request hot path.
- Strict compile-time checks wherever possible (`rustc` catches typos, invalid expressions, and mismatched DTO/provider types).

## Decisions

### 1. Security Expression Compilation + Typed Predicates + Voters

Rather than embedding a slow, dynamically-typed expression interpreter (like Symfony ExpressionLanguage) or giving up declarative attribute syntax altogether, Veyrheim uses a **two-tier compile-time security model**:

1. **Compile-time parsed `SecurityExpr` AST** for declarative string expressions in `#[api(...)]`:
   - `security = "is_authenticated()"`
   - `security = "is_granted('ROLE_ADMIN')"`
   - `security = "is_granted('ROLE_ADMIN') or is_granted('BOOK_EDIT')"`
   - Operators: `and` / `&&`, `or` / `||`, `not` / `!`, parentheses `(...)`, `true` / `false`.
   - Parsed and validated by `veyrheim-macros` at compile time into a `'static SecurityExpr` value. Malformed expressions fail compilation with a spanned error pointing at the string literal.
   - `is_granted('ATTR')` checks `principal.has_role("ATTR")` first for `ROLE_*` checks, and otherwise consults registered [`SecurityVoter`] implementations (passing the loaded resource as `subject` and `previous_data` when available).
2. **Typed Rust guard functions** (`security_fn = ...` / `security_post_denormalize_fn = ...`) for domain-specific ownership/field comparisons (such as `object.owner_id == user.subject()`):
   - Plain Rust functions `fn(&SecurityCheckContext<'_, R>) -> bool`, type-checked by `rustc` against the actual resource type `R` — zero dynamic field lookup.
3. **HTTP status semantics** (matching API Platform & RFC 9110):
   - When a security check fails and `user` is `None` (unauthenticated): return `401 Unauthorized` (`hydra:Error`).
   - When a security check fails and `user` is `Some(_)` (authenticated but lacking permission): return `403 Forbidden` (`hydra:Error`), using `security_message` if declared.
4. **Property-level security**:
   - Fields may carry `#[api(read, security = "is_granted('ROLE_ADMIN')")]`, compiled onto `PropertyMetadata.security: Option<&'static SecurityExpr>`.
   - Before serializing an item or collection, `veyrheim-axum` evaluates each secured property once for the current `Principal` + voters and passes the hidden property list via `SerializeOptions::hidden_properties`.

### 2. Pluggable Authentication (`Authenticator`)

- `veyrheim-core` defines a transport-agnostic `AuthRequest` header view and `Authenticator` trait returning `Result<Option<Principal>, ApiError>`.
- Returning `Ok(None)` proceeds as an anonymous request; returning `Ok(Some(principal))` attaches `Principal` to `ItemContext`, `CollectionContext`, `ProcessContext`, `HookEvent`, and security evaluation; returning `Err(err)` aborts immediately with a JSON-LD `hydra:Error` (e.g. `401` on expired/malformed JWT).
- `examples/bookstore` demonstrates a real HS256 JWT `Bearer` authenticator using `jsonwebtoken 12` (`rust_crypto` backend).

### 3. Provider & Processor Decoration

Users can wrap providers and processors in two complementary ways without changing `#[derive(ApiResource)]`:
- **Static composition:** wrap an inner concrete provider/processor struct and register the wrapper.
- **Runtime decoration on `App`:** `App::decorate_item_provider::<R, _>(...)`, `App::decorate_collection_provider::<R, _>(...)`, and `App::decorate_processor::<R, _>(...)` wrap the resolved `Arc<dyn Erased*>` handles during `App::build()` in registration order (ideal for logging, metrics, caching, or Phase 5 Mercure publishing).

### 4. Lifecycle Hooks & Async Dispatch

- `LifecycleHook` receives a `HookEvent` across six ordered stages: `PreRead`, `PostRead`, `PreDeserialize`, `PreValidate`, `PreProcess`, `PostProcess`. Returning `Err(ApiError)` short-circuits the pipeline cleanly with a JSON-LD error response.
- Queue-friendly async processing is supported via `messenger` on write/custom operations (defaulting status to `202 Accepted`) and `AsyncMessage<T>` / `MessageDispatcher` in `veyrheim-core`.

### 5. Custom Operations, Typed Input/Output DTOs, and Enum Resources

- Operations (`post`, `put`, `patch`, `custom`) may declare `input = MyInput` and/or `output = MyOutput`, statically verified against `Processor<R, Input, Output>` and wired via an internal `ErasedTypedOperation<R>` adapter.
- `#[derive(ApiResource)]` supports unit-variant Rust `enum`s as first-class read-only JSON-LD resources, automatically providing `GET /{path}` and `GET /{path}/{id}` without boilerplate providers.
- Optional `inventory`-based resource auto-discovery sits strictly behind the opt-in `auto-discovery` Cargo feature (`App::discover_resources()`); explicit `.resource::<R>()` remains the default.

## Consequences

- Security expressions enjoy declarative API Platform ergonomics with zero runtime parser/evaluator overhead and compile-time syntax diagnostics.
- Complex ownership checks stay 100% type-safe via `SecurityVoter` and typed `security_fn` guards.
- `veyrheim-core` remains completely independent of `axum`, `sea-orm`, and `jsonwebtoken`.

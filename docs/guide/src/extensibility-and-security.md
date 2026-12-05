# Extensibility, Custom Operations & Security

Phase 4 adds Veyrheim's full authorization model, request lifecycle hooks, provider/processor decoration, custom operations with typed DTOs, enum resources, async queue dispatch, and opt-in resource auto-discovery.

## Authentication (`Authenticator`) & Security Rules

Register a pluggable `Authenticator` on `App` to extract an optional `Principal` from incoming HTTP headers (see `examples/bookstore/src/auth/mod.rs` for an HS256 JWT implementation using `jsonwebtoken`):

```rust,ignore
App::new()
    .authenticator(JwtAuthenticator::new(secret))
    .voter(BookOwnerVoter)
    .state(db.clone())
    .resource::<Book>()
    .build()?
```

Declare security expressions at the resource, operation, or property level — parsed and validated at compile time into static `SecurityExpr` trees:

```rust,ignore
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Document",
    path = "/documents",
    provider = DocStore,
    processor = DocStore,
    operations(
        get,
        post(security = "is_authenticated()"),
        put(
            security = "is_granted('ROLE_ADMIN') or is_granted('DOC_EDIT', object)",
            security_post_denormalize_fn = prevent_owner_change,
            security_message = "You may not edit or reassign this document.",
        ),
        delete(security = "is_granted('ROLE_ADMIN')"),
    ),
)]
pub struct Document {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
    #[api(read, write, security = "is_granted('ROLE_ADMIN')")]
    pub internal_note: String,
}
```

- Unauthenticated callers failing a rule receive `401 Unauthorized`; authenticated callers receive `403 Forbidden` (with `security_message` if provided).
- `SecurityVoter` implementations handle domain-specific `is_granted('ATTR', object)` checks with access to the loaded resource and `previous_data`.
- `security_post_denormalize` / `security_post_denormalize_fn` run after deserialization with both the updated `object` and `previous_data`.
- Property-level `security = "..."` automatically redacts unauthorized fields from both item and collection JSON-LD responses.

## Custom Operations & Typed Input/Output DTOs

Declare custom routes and/or per-operation `input` and `output` DTOs verified against `Processor<R, Input, Output>`:

```rust,ignore
custom(
    name = "apply_discount",
    method = "POST",
    path = "/books/{id}/discount",
    provider = BookItemProvider,
    processor = ApplyBookDiscountProcessor,
    input = DiscountInput,
    output = DiscountOutput,
    security = "is_granted('ROLE_ADMIN')",
    status = 200,
)
```

## Read-Only Enum Resources

Derive `ApiResource` directly on any unit-variant Rust `enum` to expose `GET /{path}` and `GET /{path}/{id}` with zero boilerplate providers:

```rust,ignore
#[derive(ApiResource, Clone, Copy, Debug, PartialEq, Eq)]
#[api(short_name = "BookStatus", path = "/book-statuses")]
pub enum BookStatus {
    Draft,
    Published,
    OutOfPrint,
}
```

## Lifecycle Hooks, Decoration, Async Dispatch & Auto-Discovery

- **Lifecycle hooks:** implement `LifecycleHook` and register with `App::hook(...)` to observe or short-circuit `PreRead`, `PostRead`, `PreDeserialize`, `PreValidate`, `PreProcess`, and `PostProcess`.
- **Decoration:** wrap resolved providers or processors at `App::build()` via `App::decorate_item_provider`, `App::decorate_collection_provider`, and `App::decorate_processor` without touching resource declarations.
- **Async queue processing (`messenger`):** mark a write operation `messenger` (defaults to `202 Accepted`) and pair it with `AsyncDispatchProcessor<YourMessageDispatcher, R>`.
- **Auto-discovery:** explicit `.resource::<R>()` is the default; enable the `auto-discovery` feature and call `App::discover_resources()` to mount every linked `#[derive(ApiResource)]` via `inventory`.

# Hydra Discovery, Contexts, OpenAPI & Documentation UIs

Every Veyrheim application automatically publishes machine-readable Hydra hypermedia metadata alongside optional OpenAPI 3.1 specifications, JSON Schema Draft 2020-12 documents, and interactive documentation UIs — all generated from the static `ResourceMetadata` derived at compile time.

## Automatic Hydra Endpoints

Calling `App::build()` mounts the following JSON-LD routes automatically (with zero per-request serialization cost):

| Route | Description |
| --- | --- |
| `GET /` | Hydra API Entrypoint linking to every registered resource collection (`App::entrypoint_path` / `App::disable_entrypoint`). |
| `GET /contexts/{ShortName}` | Standalone JSON-LD `@context` mapping `@vocab`, `hydra`, custom property IRIs, and `@type: "@id"` for `Iri<T>` relations. |
| `GET /contexts/Entrypoint` | Standalone `@context` for the Entrypoint document. |
| `GET /contexts/Error` | Standalone `@context` for `hydra:Error` responses. |
| `GET /contexts/ConstraintViolation` | Standalone `@context` for `422` validation violation lists. |
| `GET /docs.jsonld` | Complete `hydra:ApiDocumentation` describing classes, properties, RDF ranges, operations, status codes, and deprecation flags. |

Every API response (items, collections, entrypoint, contexts, schemas, and errors) includes the RFC 8288 `Link` header advertising the Hydra documentation endpoint:

```http
Link: </docs.jsonld>; rel="http://www.w3.org/ns/hydra/core#apiDocumentation"
```

## Custom JSON-LD Types & Property IRIs

Annotate resources with `types = [...]` and fields with `iri = "..."` to align your API with shared vocabularies such as [Schema.org](https://schema.org/):

```rust,ignore
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    operations(get(provider = BookItemProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, iri = "https://schema.org/name")]
    pub title: String,
    #[api(read, write, iri = "https://schema.org/author")]
    pub author: Iri<Author>,
}
```

`/contexts/Book` emits:

```json
{
  "@context": {
    "@vocab": "/docs.jsonld#",
    "hydra": "http://www.w3.org/ns/hydra/core#",
    "id": "Book/id",
    "title": "https://schema.org/name",
    "author": {
      "@id": "https://schema.org/author",
      "@type": "@id"
    }
  }
}
```

## Operation Overrides (`status`, `deprecated`, `sunset`)

Operations accept optional compile-time overrides checked by `#[derive(ApiResource)]`:

```rust,ignore
operations(
    get(
        provider = ArticleStore,
        deprecated = "Use /v2/articles/{id} instead.",
        sunset = "Sat, 31 Dec 2026 23:59:59 GMT",
    ),
    post(processor = ArticleStore, status = 202),
    delete(provider = ArticleStore, processor = DeleteArticleProcessor, status = 200),
)
```

- `status = <code>` (validated to `100..=599` at compile time) overrides the HTTP response status code as well as the OpenAPI and `hydra:statusCodes` metadata.
- `deprecated` or `deprecated = "reason"` emits `Deprecation: true` on HTTP responses, `owl:deprecated: true` in `/docs.jsonld`, and `deprecated: true` (with description) in OpenAPI 3.1.
- `sunset = "<HTTP-date>"` emits the RFC 8594 `Sunset` header on HTTP responses and documents it in OpenAPI 3.1.

## OpenAPI 3.1, JSON Schema Draft 2020-12 & Documentation UIs

With the `openapi` feature (enabled by default), Veyrheim exposes:

- **OpenAPI 3.1 JSON** at `{docs_path}.json` (e.g. `/docs.json`), including `HydraEntrypoint`, `HydraPartialCollectionView`, `HydraIriTemplate`, `HydraError`, `HydraConstraintViolation`, JSON-LD examples, and configured security schemes (`OpenApiInfo::with_bearer_jwt_auth`, `OpenApiInfo::with_api_key_header`).
- **JSON Schema Draft 2020-12** at `GET /schemas/{ShortName}.json`, `/schemas/HydraError.json`, and `/schemas/ConstraintViolation.json` (served as `application/schema+json`), plus programmatic export via `BuiltApp::json_schema(short_name, SchemaTarget::Item | Collection | Write | Patch)`.
- **Interactive UIs** behind opt-in feature flags:
  - `swagger-ui`: `App::docs("/docs")`
  - `redoc`: `App::redoc("/redoc")`
  - `scalar`: `App::scalar("/scalar")`

```rust,ignore
let built = App::new()
    .provider(BookItemProvider::new(db.clone()))
    .resource::<Book>()
    .openapi_info(
        OpenApiInfo::new("Bookstore API", "1.0.0")
            .with_description("JSON-LD / Hydra API built with Veyrheim.")
            .with_bearer_jwt_auth("bearerAuth"),
    )
    .docs("/docs")
    .redoc("/redoc")
    .scalar("/scalar")
    .build()?;
```

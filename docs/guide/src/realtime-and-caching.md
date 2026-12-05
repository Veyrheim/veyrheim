# Real-Time Mercure & HTTP Caching

Veyrheim provides first-class real-time JSON-LD updates via the [Mercure protocol](https://mercure.rocks/) (`veyrheim-mercure`) and RFC 9110 HTTP caching with IRI-based proxy invalidation (`veyrheim-cache`) — both implemented as opt-in features without leaking transport or proxy concerns into your resource contracts.

## Real-Time Publishing with Mercure

Enable the `mercure` feature on `veyrheim` and annotate any resource with `#[api(mercure)]` (or `#[api(mercure(private = true, include_collection = true, topics = ["/feed"]))]`):

```rust,ignore
#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    mercure,
    operations(get(provider = BookItemProvider), post(processor = CreateBookProcessor), ...)
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write)]
    pub title: String,
}
```

Wire your Mercure hub on `App`:

```rust,ignore
use veyrheim::mercure::HttpMercurePublisher;

let hub_url = "https://hub.example.com/.well-known/mercure";
let publisher = HttpMercurePublisher::with_hs256_secret(hub_url, mercure_secret);

let app = App::new()
    .state(db.clone())
    .mercure(hub_url, publisher)
    .resource::<Book>()
    .build()?;
```

What happens automatically:
- Every response for `Book` appends `Link: <hub_url>; rel="mercure"` alongside the Hydra `Link` header.
- On `POST`, `PUT`, and `PATCH`, Veyrheim publishes the full JSON-LD item payload to the item topic (`/books/{id}`) and collection topic (`/books`).
- On `DELETE`, Veyrheim publishes `{ "@id": "/books/{id}" }` so subscribers evict removed items.
- For tests, swap `HttpMercurePublisher` for `InMemoryMercurePublisher`.

## HTTP Caching (`ETag`, `Cache-Control`, `Vary`, `Cache-Tags`)

Enable the `cache` feature and declare caching directives globally (`App::default_cache_headers`), per resource, or per operation:

```rust,ignore
#[api(
    short_name = "Book",
    path = "/books",
    cache(
        max_age = 30,
        shared_max_age = 120,
        stale_while_revalidate = 60,
        public = true,
        vary = ["Accept", "Authorization"],
        etag = true,
    ),
    ...
)]
```

On `GET` item, collection, and subresource requests:
- Computes an RFC 9110 strong SHA-256 `ETag` over the serialized JSON-LD bytes.
- Evaluates `If-None-Match` and returns `304 Not Modified` with an empty body when unchanged.
- Emits `Cache-Control`, `Vary`, and `Cache-Tags` containing every canonical IRI represented in the payload (`/books`, `/books/{id}`, `/authors/{author_id}`).

## IRI-Based Cache Invalidation (`CachePurger`)

Register a `CachePurger` via `App::cache_purger(...)` to automatically purge affected IRIs after every `POST`, `PUT`, `PATCH`, or `DELETE`:

```rust,ignore
use veyrheim::cache::VarnishBanPurger;

let purger = VarnishBanPurger::new(vec!["http://varnish:80".to_owned()]);

let app = App::new()
    .state(db.clone())
    .cache_purger(purger)
    .resource::<Book>()
    .build()?;
```

`VarnishBanPurger` sends an HTTP `BAN` request with `ApiPlatform-Ban-Regex: (^|,)(/authors/...|/books|/books/...)(,|$)` compatible with Varnish and Souin caches. For unit/integration tests, use `InMemoryCachePurger`.

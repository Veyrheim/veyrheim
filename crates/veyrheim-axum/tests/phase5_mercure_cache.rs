//! End-to-end Phase 5 Axum integration tests: HTTP caching (`ETag`, `Cache-Control`, `Vary`,
//! `Cache-Tags`, `If-None-Match` -> `304 Not Modified`), IRI-based cache purging via
//! `App::cache_purger`, and Mercure discovery `Link` headers + real-time JSON-LD publishing via
//! `App::mercure`.

#![cfg(all(feature = "cache", feature = "mercure"))]

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LINK, VARY};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim_axum::App;
use veyrheim_cache::InMemoryCachePurger;
use veyrheim_core::{
    ApiError, CollectionContext, CollectionProvider, HttpMethod, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};
use veyrheim_macros::ApiResource;
use veyrheim_mercure::InMemoryMercurePublisher;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "CatalogItem",
    path = "/catalog-items",
    provider = CatalogStore,
    processor = CatalogStore,
    mercure(include_collection = true),
    cache(
        max_age = 60,
        shared_max_age = 120,
        stale_while_revalidate = 30,
        public = true,
        vary = ["Accept", "Authorization"],
        etag = true,
    ),
    operations(get, get_collection, post, patch, delete),
)]
struct CatalogItem {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    name: String,
}

#[derive(Default, Clone)]
struct CatalogStore {
    items: Arc<Mutex<BTreeMap<i32, CatalogItem>>>,
}

impl ItemProvider<CatalogItem> for CatalogStore {
    fn provide(
        &self,
        ctx: &ItemContext<CatalogItem>,
    ) -> impl Future<Output = Result<Option<CatalogItem>, ApiError>> + Send {
        std::future::ready(Ok(self.items.lock().expect("lock").get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<CatalogItem> for CatalogStore {
    fn provide(
        &self,
        ctx: &CollectionContext<CatalogItem>,
    ) -> impl Future<Output = Result<Page<CatalogItem>, ApiError>> + Send {
        let items: Vec<CatalogItem> = self.items.lock().expect("lock").values().cloned().collect();
        let total = items.len() as u64;
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<CatalogItem> for CatalogStore {
    fn process(
        &self,
        mut item: CatalogItem,
        ctx: &ProcessContext<CatalogItem>,
    ) -> impl Future<Output = Result<Option<CatalogItem>, ApiError>> + Send {
        let mut guard = self.items.lock().expect("lock");
        if ctx.operation().method == HttpMethod::Delete {
            guard.remove(&item.id);
            return std::future::ready(Ok(None));
        }
        if ctx.previous_data().is_none() {
            let next = i32::try_from(guard.len()).unwrap_or(0) + 1;
            item.id = next;
        }
        guard.insert(item.id, item.clone());
        std::future::ready(Ok(Some(item)))
    }
}

async fn send_req(
    router: &axum::Router,
    method: Method,
    uri: &str,
    content_type: Option<&str>,
    if_none_match: Option<&str>,
    body: Option<Value>,
) -> axum::response::Response {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(ACCEPT, "application/ld+json");
    if let Some(ct) = content_type {
        builder = builder.header(CONTENT_TYPE, ct);
    }
    if let Some(inm) = if_none_match {
        builder = builder.header(IF_NONE_MATCH, inm);
    }
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    router
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}

fn build_phase5_router(
    mercure_pub: InMemoryMercurePublisher,
    cache_purger: InMemoryCachePurger,
) -> axum::Router {
    App::new()
        .provider(CatalogStore::default())
        .mercure("https://hub.example.com/.well-known/mercure", mercure_pub)
        .cache_purger(cache_purger)
        .resource::<CatalogItem>()
        .build()
        .expect("build")
        .into_router()
}

#[tokio::test]
async fn http_caching_headers_and_304_not_modified() {
    let router = build_phase5_router(InMemoryMercurePublisher::new(), InMemoryCachePurger::new());

    let resp = send_req(
        &router,
        Method::POST,
        "/catalog-items",
        Some("application/ld+json"),
        None,
        Some(json!({ "name": "Compass" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = send_req(&router, Method::GET, "/catalog-items/1", None, None, None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let etag = resp
        .headers()
        .get(ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        resp.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=60, s-maxage=120, stale-while-revalidate=30"
    );
    assert_eq!(resp.headers().get(VARY).unwrap(), "Accept, Authorization");
    assert_eq!(
        resp.headers().get("cache-tags").unwrap(),
        "/catalog-items/1"
    );

    // Matching If-None-Match -> 304 Not Modified with empty body
    let resp = send_req(
        &router,
        Method::GET,
        "/catalog-items/1",
        None,
        Some(&etag),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(resp.headers().get(ETAG).unwrap(), etag.as_str());
    assert!(
        axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .is_empty()
    );

    // Mutate item -> old ETag returns 200 OK with fresh ETag
    let resp = send_req(
        &router,
        Method::PATCH,
        "/catalog-items/1",
        Some("application/merge-patch+json"),
        None,
        Some(json!({ "name": "Brass Compass" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = send_req(
        &router,
        Method::GET,
        "/catalog-items/1",
        None,
        Some(&etag),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_ne!(resp.headers().get(ETAG).unwrap().to_str().unwrap(), etag);
}

#[tokio::test]
async fn mercure_discovery_publishing_and_iri_cache_purging() {
    let mercure_pub = InMemoryMercurePublisher::new();
    let cache_purger = InMemoryCachePurger::new();
    let router = build_phase5_router(mercure_pub.clone(), cache_purger.clone());

    // POST -> Mercure publish + cache purge + both Hydra & Mercure Link headers
    let resp = send_req(
        &router,
        Method::POST,
        "/catalog-items",
        Some("application/ld+json"),
        None,
        Some(json!({ "name": "Compass" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let links: Vec<&str> = resp
        .headers()
        .get_all(LINK)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    assert!(
        links
            .iter()
            .any(|l| l.contains("hydra/core#apiDocumentation"))
    );
    assert!(links.contains(&r#"<https://hub.example.com/.well-known/mercure>; rel="mercure""#));
    assert_eq!(
        mercure_pub.updates()[0].topics,
        vec!["/catalog-items/1", "/catalog-items"]
    );
    assert_eq!(
        cache_purger.purged_batches()[0],
        vec!["/catalog-items", "/catalog-items/1"]
    );

    // PATCH -> publishes updated JSON-LD
    let resp = send_req(
        &router,
        Method::PATCH,
        "/catalog-items/1",
        Some("application/merge-patch+json"),
        None,
        Some(json!({ "name": "Brass Compass" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let patch_payload: Value = serde_json::from_str(&mercure_pub.updates()[1].data).unwrap();
    assert_eq!(patch_payload["name"], "Brass Compass");

    // DELETE -> publishes {"@id": "/catalog-items/1"} tombstone and purges IRIs
    let resp = send_req(
        &router,
        Method::DELETE,
        "/catalog-items/1",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let del_payload: Value = serde_json::from_str(&mercure_pub.updates()[2].data).unwrap();
    assert_eq!(del_payload, json!({ "@id": "/catalog-items/1" }));
    assert_eq!(cache_purger.purged_batches().len(), 3);
}

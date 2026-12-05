//! Criterion benchmark suite comparing **Veyrheim (`veyrheim-http`)** against a hand-written
//! raw HTTP router baseline on identical in-memory JSON-LD / Hydra workloads.

use std::collections::HashMap;
use std::future::Future;
use std::hint::black_box;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{ACCEPT, CONTENT_TYPE};
use axum::http::{Method, Request, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use criterion::{Criterion, criterion_group, criterion_main};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::runtime::Runtime;
use tower::ServiceExt;
use uuid::Uuid;
use veyrheim_core::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor, SingleId,
};
use veyrheim_http::App;
use veyrheim_macros::ApiResource;

#[derive(ApiResource, Validate, Default, Clone, Debug, Serialize)]
#[api(
    crate = ::veyrheim_core,
    short_name = "BenchItem",
    path = "/items",
    types = ["https://schema.org/Thing"],
    provider = BenchStore,
    processor = BenchStore,
    pagination(items_per_page = 30, client_items_per_page = true),
    validate,
    operations(get, get_collection, post),
)]
struct BenchItem {
    #[api(read, identifier)]
    #[garde(skip)]
    id: Uuid,
    #[api(read, write)]
    #[garde(length(min = 1, max = 120))]
    title: String,
    #[api(read, write)]
    #[garde(skip)]
    rank: i32,
}

#[derive(Clone)]
struct BenchStore {
    by_id: Arc<HashMap<Uuid, BenchItem>>,
    ordered: Arc<Vec<BenchItem>>,
}

impl BenchStore {
    fn seeded(count: usize) -> (Self, Uuid) {
        let mut by_id = HashMap::with_capacity(count);
        let mut ordered = Vec::with_capacity(count);
        for i in 0..count {
            let id = Uuid::now_v7();
            let item = BenchItem {
                id,
                title: format!("Item #{i}"),
                rank: i32::try_from(i).unwrap_or(0),
            };
            by_id.insert(id, item.clone());
            ordered.push(item);
        }
        let first_id = ordered[0].id;
        (
            Self {
                by_id: Arc::new(by_id),
                ordered: Arc::new(ordered),
            },
            first_id,
        )
    }
}

impl ItemProvider<BenchItem, SingleId<Uuid>> for BenchStore {
    fn provide(
        &self,
        ctx: &ItemContext<BenchItem, SingleId<Uuid>>,
    ) -> impl Future<Output = Result<Option<BenchItem>, ApiError>> + Send {
        std::future::ready(Ok(self.by_id.get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<BenchItem, ()> for BenchStore {
    fn provide(
        &self,
        ctx: &CollectionContext<BenchItem, ()>,
    ) -> impl Future<Output = Result<Page<BenchItem>, ApiError>> + Send {
        let total = self.ordered.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let slice = self
            .ordered
            .iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();
        std::future::ready(Ok(Page::numbered(
            slice,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<BenchItem, BenchItem, BenchItem, SingleId<Uuid>> for BenchStore {
    fn process(
        &self,
        mut data: BenchItem,
        _ctx: &ProcessContext<BenchItem, SingleId<Uuid>>,
    ) -> impl Future<Output = Result<Option<BenchItem>, ApiError>> + Send {
        data.id = Uuid::now_v7();
        std::future::ready(Ok(Some(data)))
    }
}

#[derive(Deserialize)]
struct RawCreateInput {
    title: String,
    rank: i32,
}

fn build_raw_router(store: BenchStore) -> Router {
    Router::new()
        .route(
            "/items/{id}",
            get(
                |State(store): State<BenchStore>, Path(id): Path<Uuid>| async move {
                    let Some(item) = store.by_id.get(&id) else {
                        return (StatusCode::NOT_FOUND, Json(json!({ "status": 404 })));
                    };
                    (
                        StatusCode::OK,
                        Json(json!({
                            "@context": "/contexts/BenchItem",
                            "@id": format!("/items/{}", item.id),
                            "@type": "https://schema.org/Thing",
                            "id": item.id,
                            "title": item.title,
                            "rank": item.rank,
                        })),
                    )
                },
            ),
        )
        .route(
            "/items",
            get(|State(store): State<BenchStore>| async move {
                let members: Vec<_> = store
                    .ordered
                    .iter()
                    .take(30)
                    .map(|item| {
                        json!({
                            "@id": format!("/items/{}", item.id),
                            "@type": "https://schema.org/Thing",
                            "id": item.id,
                            "title": item.title,
                            "rank": item.rank,
                        })
                    })
                    .collect();
                (
                    StatusCode::OK,
                    Json(json!({
                        "@context": "/contexts/BenchItem",
                        "@id": "/items",
                        "@type": "hydra:Collection",
                        "hydra:totalItems": store.ordered.len(),
                        "hydra:member": members,
                    })),
                )
            })
            .post(|Json(input): Json<RawCreateInput>| async move {
                let id = Uuid::now_v7();
                (
                    StatusCode::CREATED,
                    Json(json!({
                        "@context": "/contexts/BenchItem",
                        "@id": format!("/items/{id}"),
                        "@type": "https://schema.org/Thing",
                        "id": id,
                        "title": input.title,
                        "rank": input.rank,
                    })),
                )
            }),
        )
        .with_state(store)
}

fn build_veyrheim_router(store: BenchStore) -> Router {
    App::new()
        .provider(store)
        .resource::<BenchItem>()
        .build()
        .expect("build benchmark app")
        .into_router()
}

async fn send_request(router: &Router, req: Request<Body>) -> usize {
    let resp = router.clone().oneshot(req).await.expect("router oneshot");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("read body");
    bytes.len()
}

fn bench_get_item(c: &mut Criterion) {
    let rt = Runtime::new().expect("tokio runtime");
    let (store, first_id) = BenchStore::seeded(100);
    let raw = build_raw_router(store.clone());
    let veyrheim = build_veyrheim_router(store);
    let uri = format!("/items/{first_id}");

    let mut group = c.benchmark_group("get_item");
    group.bench_function("raw_http_router", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::GET)
                .uri(&uri)
                .body(Body::empty())
                .expect("request");
            black_box(send_request(&raw, req).await)
        });
    });
    group.bench_function("veyrheim_jsonld", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::GET)
                .uri(&uri)
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .expect("request");
            black_box(send_request(&veyrheim, req).await)
        });
    });
    group.finish();
}

fn bench_get_collection(c: &mut Criterion) {
    let rt = Runtime::new().expect("tokio runtime");
    let (store, _) = BenchStore::seeded(100);
    let raw = build_raw_router(store.clone());
    let veyrheim = build_veyrheim_router(store);

    let mut group = c.benchmark_group("get_collection_30");
    group.bench_function("raw_http_router", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::GET)
                .uri("/items")
                .body(Body::empty())
                .expect("request");
            black_box(send_request(&raw, req).await)
        });
    });
    group.bench_function("veyrheim_hydra_collection", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::GET)
                .uri("/items?page=1&itemsPerPage=30")
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .expect("request");
            black_box(send_request(&veyrheim, req).await)
        });
    });
    group.finish();
}

fn bench_post_create(c: &mut Criterion) {
    let rt = Runtime::new().expect("tokio runtime");
    let (store, _) = BenchStore::seeded(10);
    let raw = build_raw_router(store.clone());
    let veyrheim = build_veyrheim_router(store);
    let payload: Vec<u8> = br#"{"title":"Benchmark Item","rank":42}"#.to_vec();

    let mut group = c.benchmark_group("post_create");
    group.bench_function("raw_http_router", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/items")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(payload.clone()))
                .expect("request");
            black_box(send_request(&raw, req).await)
        });
    });
    group.bench_function("veyrheim_validated_jsonld", |b| {
        b.to_async(&rt).iter(|| async {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/items")
                .header(ACCEPT, "application/ld+json")
                .header(CONTENT_TYPE, "application/ld+json")
                .body(Body::from(payload.clone()))
                .expect("request");
            black_box(send_request(&veyrheim, req).await)
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_get_item,
    bench_get_collection,
    bench_post_create
);
criterion_main!(benches);

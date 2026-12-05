//! Integration tests for `#[provider(...)]`, `#[processor(...)]`, and `App::state(...)`
//! startup dependency injection.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use http::header::{ACCEPT, CONTENT_TYPE};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim_core::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};
use veyrheim_http::{App, BuildError};
use veyrheim_macros::{ApiResource, processor, provider};

type SharedItems = Arc<Mutex<BTreeMap<i32, Gadget>>>;

#[derive(Clone)]
struct LabelPrefix(&'static str);

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Gadget",
    path = "/gadgets",
    operations(
        get(provider = GadgetItemProvider),
        get_collection(provider = GadgetCollectionProvider),
        post(processor = CreateGadgetProcessor),
    ),
)]
struct Gadget {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    label: String,
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "StatusPing",
    path = "/status-pings",
    operations(
        get(provider = StatusPingProvider),
    ),
)]
struct StatusPing {
    #[api(read, identifier)]
    id: i32,
    #[api(read)]
    ok: bool,
}

/// Loads a gadget from shared state injected once at startup.
#[provider(crate = ::veyrheim_core, store: SharedItems)]
impl ItemProvider<Gadget> for GadgetItemProvider {
    fn provide(
        &self,
        ctx: &ItemContext<Gadget>,
    ) -> impl Future<Output = Result<Option<Gadget>, ApiError>> + Send {
        std::future::ready(Ok(self.store.lock().expect("lock").get(ctx.id()).cloned()))
    }
}

/// Lists all gadgets from shared state injected once at startup.
#[provider(crate = ::veyrheim_core, store: SharedItems)]
impl CollectionProvider<Gadget> for GadgetCollectionProvider {
    fn provide(
        &self,
        ctx: &CollectionContext<Gadget>,
    ) -> impl Future<Output = Result<Page<Gadget>, ApiError>> + Send {
        let items: Vec<Gadget> = self.store.lock().expect("lock").values().cloned().collect();
        let total = items.len() as u64;
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

/// Persists a new gadget using two injected shared dependencies.
#[processor(crate = ::veyrheim_core, store: SharedItems, prefix: LabelPrefix)]
impl Processor<Gadget> for CreateGadgetProcessor {
    fn process(
        &self,
        mut gadget: Gadget,
        _ctx: &ProcessContext<Gadget>,
    ) -> impl Future<Output = Result<Option<Gadget>, ApiError>> + Send {
        let mut guard = self.store.lock().expect("lock");
        let next_id = i32::try_from(guard.len()).unwrap_or(0) + 1;
        gadget.id = next_id;
        gadget.label = format!("{}{}", self.prefix.0, gadget.label);
        guard.insert(next_id, gadget.clone());
        std::future::ready(Ok(Some(gadget)))
    }
}

/// Stateless zero-dependency provider requiring no `.state(...)` or `.provider(...)` call.
#[provider(crate = ::veyrheim_core)]
impl ItemProvider<StatusPing> for StatusPingProvider {
    fn provide(
        &self,
        ctx: &ItemContext<StatusPing>,
    ) -> impl Future<Output = Result<Option<StatusPing>, ApiError>> + Send {
        std::future::ready(Ok(Some(StatusPing {
            id: *ctx.id(),
            ok: true,
        })))
    }
}

async fn read_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    serde_json::from_slice(&bytes).expect("valid json")
}

#[test]
fn build_fails_fast_when_required_shared_state_is_missing() {
    let err = App::new()
        .resource::<Gadget>()
        .build()
        .err()
        .expect("build must fail when shared state is missing");

    let BuildError::MissingBindings(ref missing) = err;
    assert_eq!(missing.len(), 3);
    assert!(missing.iter().all(|b| b.missing_state.is_some()));
    let msg = err.to_string();
    assert!(msg.contains("requires shared state"));
    assert!(msg.contains(".state(...)"));
}

#[tokio::test]
async fn provider_and_processor_macros_resolve_from_app_state_and_allow_overrides() {
    let store: SharedItems = Arc::new(Mutex::new(BTreeMap::new()));
    let router = App::new()
        .state(Arc::clone(&store))
        .state(LabelPrefix("v1:"))
        .resource::<Gadget>()
        .resource::<StatusPing>()
        .build()
        .expect("build app from shared state only")
        .into_router();

    // 1. POST /gadgets uses CreateGadgetProcessor injected with both `store` and `prefix`
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/gadgets")
                .header(ACCEPT, "application/ld+json")
                .header(CONTENT_TYPE, "application/ld+json")
                .body(Body::from(json!({ "label": "Widget" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = read_json(resp).await;
    assert_eq!(created["label"], "v1:Widget");

    // 2. GET /gadgets/1 uses GadgetItemProvider injected with `store`
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/gadgets/1")
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(read_json(resp).await["label"], "v1:Widget");

    // 3. Zero-arg #[provider] works with zero registration calls
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/status-pings/42")
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(read_json(resp).await["ok"], true);

    // 4. Explicit `.provider(...)` takes precedence over `.state(...)`
    let override_store: SharedItems = Arc::new(Mutex::new(BTreeMap::from([(
        1,
        Gadget {
            id: 1,
            label: "overridden".to_owned(),
        },
    )])));
    let overridden_router = App::new()
        .state(store)
        .state(LabelPrefix("v1:"))
        .provider(GadgetItemProvider::new(override_store))
        .resource::<Gadget>()
        .build()
        .expect("build overridden app")
        .into_router();

    let resp = overridden_router
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/gadgets/1")
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(read_json(resp).await["label"], "overridden");
}

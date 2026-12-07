//! End-to-end request pipeline tests using in-memory providers and processors.

#![cfg(all(feature = "macros", feature = "http"))]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use http::header::{ACCEPT, CONTENT_LOCATION, CONTENT_TYPE, LOCATION};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim::ApiResource;
use veyrheim::core::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};
use veyrheim::http::{App, BuildError};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Note",
    path = "/notes",
    types = ["https://schema.org/TextDigitalDocument"],
    pagination(items_per_page = 2, max_items_per_page = 5, client_items_per_page = true),
    operations(
        get(provider = NoteStore),
        get_collection(provider = NoteStore),
        post(processor = NoteStore),
        patch(provider = NoteStore, processor = NoteStore),
        delete(provider = NoteStore, processor = DeleteNoteProcessor),
    ),
)]
struct Note {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    title: String,
    #[api(read, write)]
    body: Option<String>,
}

#[derive(Default, Clone)]
struct SharedState {
    next_id: i32,
    items: BTreeMap<i32, Note>,
    last_previous_title: Option<String>,
    collection_calls: usize,
}

#[derive(Clone)]
struct NoteStore {
    state: Arc<Mutex<SharedState>>,
}

impl NoteStore {
    fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SharedState {
                next_id: 1,
                ..Default::default()
            })),
        }
    }
}

impl ItemProvider<Note> for NoteStore {
    fn provide(
        &self,
        ctx: &ItemContext<Note>,
    ) -> impl std::future::Future<Output = Result<Option<Note>, ApiError>> + Send {
        let guard = self.state.lock().expect("lock");
        std::future::ready(Ok(guard.items.get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<Note> for NoteStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Note>,
    ) -> impl std::future::Future<Output = Result<Page<Note>, ApiError>> + Send {
        let mut guard = self.state.lock().expect("lock");
        guard.collection_calls += 1;

        let total = guard.items.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let page_items = guard
            .items
            .values()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();

        std::future::ready(Ok(Page::numbered(
            page_items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<Note> for NoteStore {
    fn process(
        &self,
        mut note: Note,
        ctx: &ProcessContext<Note>,
    ) -> impl std::future::Future<Output = Result<Option<Note>, ApiError>> + Send {
        let mut guard = self.state.lock().expect("lock");
        let res = if let Some(prev) = ctx.previous_data() {
            guard.last_previous_title = Some(prev.title.clone());
            guard.items.insert(note.id, note.clone());
            Ok(Some(note))
        } else {
            let id = guard.next_id;
            guard.next_id += 1;
            note.id = id;
            guard.items.insert(id, note.clone());
            Ok(Some(note))
        };
        std::future::ready(res)
    }
}

struct DeleteNoteProcessor {
    state: Arc<Mutex<SharedState>>,
}

impl Processor<Note> for DeleteNoteProcessor {
    fn process(
        &self,
        note: Note,
        ctx: &ProcessContext<Note>,
    ) -> impl std::future::Future<Output = Result<Option<Note>, ApiError>> + Send {
        let mut guard = self.state.lock().expect("lock");
        assert!(
            ctx.previous_data().is_some(),
            "DELETE must pass previous_data"
        );
        guard.items.remove(&note.id);
        std::future::ready(Ok(None))
    }
}

async fn read_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    serde_json::from_slice(&bytes).expect("valid json")
}

#[test]
fn build_fails_fast_listing_all_missing_providers_and_processors() {
    let err = App::new()
        .resource::<Note>()
        .build()
        .err()
        .expect("build must fail when providers/processors are unregistered");

    let BuildError::MissingBindings(ref missing) = err else {
        panic!("expected MissingBindings, got {err}");
    };
    // Note declares 5 ops with 7 total bindings (get, get_collection, post, patch(2), delete(2)).
    assert_eq!(missing.len(), 7);
    let msg = err.to_string();
    assert!(msg.contains("Note (GET /notes/{id})"));
    assert!(msg.contains("Note (POST /notes)"));
    assert!(msg.contains("DeleteNoteProcessor"));
}

#[tokio::test]
async fn crud_create_read_patch_and_delete_pipeline() {
    let store = NoteStore::new();
    let shared = Arc::clone(&store.state);
    let router = App::new()
        .provider(store.clone())
        .processor(DeleteNoteProcessor {
            state: Arc::clone(&shared),
        })
        .resource::<Note>()
        .build()
        .expect("build app")
        .into_router();

    // 1. POST /notes -> 201 Created with Location + Content-Location
    let req = Request::builder()
        .method(Method::POST)
        .uri("/notes")
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(Body::from(
            json!({ "title": "First", "body": "Initial" }).to_string(),
        ))
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    assert_eq!(resp.headers().get(LOCATION).unwrap(), "/notes/1");
    assert_eq!(resp.headers().get(CONTENT_LOCATION).unwrap(), "/notes/1");
    let created = read_json(resp).await;
    assert_eq!(created["@context"], "/contexts/Note");
    assert_eq!(created["@id"], "/notes/1");
    assert_eq!(created["@type"], "https://schema.org/TextDigitalDocument");
    assert_eq!(created["title"], "First");
    assert_eq!(created["body"], "Initial");

    // 2. PATCH /notes/1 clearing nullable `body` while preserving `title`
    let req = Request::builder()
        .method(Method::PATCH)
        .uri("/notes/1")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(Body::from(r#"{"body": null}"#))
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
    let patched = read_json(resp).await;
    assert_eq!(patched["title"], "First");
    assert_eq!(patched["body"], Value::Null);
    assert_eq!(
        shared.lock().expect("lock").last_previous_title.as_deref(),
        Some("First")
    );

    // 3. PATCH /notes/1 attempting to set non-nullable `title` to null -> 400
    let req = Request::builder()
        .method(Method::PATCH)
        .uri("/notes/1")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(Body::from(r#"{"title": null}"#))
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let err = read_json(resp).await;
    assert_eq!(err["@type"], "hydra:Error");

    // 4. DELETE /notes/1 -> 204, then GET /notes/1 -> 404 Hydra error
    let req = Request::builder()
        .method(Method::DELETE)
        .uri("/notes/1")
        .body(Body::empty())
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let req = Request::builder()
        .method(Method::GET)
        .uri("/notes/1")
        .body(Body::empty())
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let not_found = read_json(resp).await;
    assert_eq!(not_found["@type"], "hydra:Error");
    assert_eq!(not_found["status"], 404);
}

#[tokio::test]
async fn collection_pagination_and_early_query_validation() {
    let store = NoteStore::new();
    let shared = Arc::clone(&store.state);
    let router = App::new()
        .provider(store.clone())
        .processor(DeleteNoteProcessor {
            state: Arc::clone(&shared),
        })
        .resource::<Note>()
        .build()
        .expect("build app")
        .into_router();

    for title in ["First", "Second", "Third"] {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/notes")
            .header(CONTENT_TYPE, "application/ld+json")
            .body(Body::from(json!({ "title": title }).to_string()))
            .expect("req");
        let resp = router.clone().oneshot(req).await.expect("resp");
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // GET /notes?page=2 -> hydra:Collection with hydra:view
    let req = Request::builder()
        .method(Method::GET)
        .uri("/notes?page=2")
        .body(Body::empty())
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
    let col = read_json(resp).await;
    assert_eq!(col["@type"], "hydra:Collection");
    assert_eq!(col["hydra:totalItems"], 3);
    assert_eq!(col["hydra:member"].as_array().unwrap().len(), 1);
    assert_eq!(col["hydra:member"][0]["title"], "Third");
    assert_eq!(col["hydra:view"]["hydra:previous"], "/notes?page=1");

    // Invalid pagination fails with 400 Hydra error BEFORE provider is called
    let calls_before = shared.lock().expect("lock").collection_calls;
    let req = Request::builder()
        .method(Method::GET)
        .uri("/notes?page=0")
        .body(Body::empty())
        .expect("req");
    let resp = router.oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let err = read_json(resp).await;
    assert_eq!(err["@type"], "hydra:Error");
    assert_eq!(err["status"], 400);
    assert_eq!(
        shared.lock().expect("lock").collection_calls,
        calls_before,
        "provider must not be invoked on invalid pagination"
    );
}

#[tokio::test]
async fn strict_content_negotiation_and_opt_in_json_alias() {
    let store = NoteStore::new();
    let strict_router = App::new()
        .provider(store.clone())
        .processor(DeleteNoteProcessor {
            state: Arc::clone(&store.state),
        })
        .resource::<Note>()
        .build()
        .expect("build")
        .into_router();

    // Strict mode rejects Accept: application/json -> 406
    let req = Request::builder()
        .method(Method::GET)
        .uri("/notes")
        .header(ACCEPT, "application/json")
        .body(Body::empty())
        .expect("req");
    let resp = strict_router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
    assert_eq!(read_json(resp).await["@type"], "hydra:Error");

    // Strict mode rejects POST Content-Type: application/json -> 415
    let req = Request::builder()
        .method(Method::POST)
        .uri("/notes")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"title": "Blocked"}"#))
        .expect("req");
    let resp = strict_router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(read_json(resp).await["@type"], "hydra:Error");

    // Opt-in alias accepts application/json on GET and POST, but still returns application/ld+json
    let alias_router = App::new()
        .provider(store.clone())
        .processor(DeleteNoteProcessor {
            state: Arc::clone(&store.state),
        })
        .resource::<Note>()
        .allow_json_media_type_alias(true)
        .build()
        .expect("build")
        .into_router();

    let req = Request::builder()
        .method(Method::POST)
        .uri("/notes")
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"title": "Allowed via alias"}"#))
        .expect("req");
    let resp = alias_router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    assert_eq!(read_json(resp).await["@id"], "/notes/1");

    // PATCH still strictly requires application/merge-patch+json even with alias enabled
    let req = Request::builder()
        .method(Method::PATCH)
        .uri("/notes/1")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"title": "Nope"}"#))
        .expect("req");
    let resp = alias_router.oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[cfg(feature = "openapi")]
#[tokio::test]
async fn openapi_spec_and_swagger_ui_routes_are_mounted() {
    let store = NoteStore::new();
    let router = App::new()
        .provider(store.clone())
        .processor(DeleteNoteProcessor {
            state: Arc::clone(&store.state),
        })
        .resource::<Note>()
        .docs("/docs")
        .build()
        .expect("build")
        .into_router();

    let req = Request::builder()
        .method(Method::GET)
        .uri("/docs.json")
        .body(Body::empty())
        .expect("req");
    let resp = router.clone().oneshot(req).await.expect("resp");
    assert_eq!(resp.status(), StatusCode::OK);
    let doc = read_json(resp).await;
    assert_eq!(doc["openapi"], "3.1.0");
    assert!(doc["paths"]["/notes"]["get"].is_object());
    assert!(doc["paths"]["/notes/{id}"]["patch"].is_object());

    #[cfg(feature = "swagger-ui")]
    {
        let req = Request::builder()
            .method(Method::GET)
            .uri("/docs/")
            .body(Body::empty())
            .expect("req");
        let resp = router.oneshot(req).await.expect("resp");
        assert_eq!(resp.status(), StatusCode::OK);
    }
}

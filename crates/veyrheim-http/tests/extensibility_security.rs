//! End-to-end extensibility and security tests: authentication, security rules, voters, `security_post_denormalize`,
//! property-level security, resource shorthand, custom ops & typed input/output DTOs, enum
//! resources, provider/processor decoration, lifecycle hooks, and async `messenger` dispatch.

use std::any::Any;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim_core::{
    ApiError, ApiResource, AsyncDispatchProcessor, AsyncMessage, AuthRequest, Authenticator,
    BoxFuture, CollectionContext, CollectionProvider, ErasedItemProvider, ErasedProcessor,
    HookEvent, HookStage, ItemContext, ItemProvider, LifecycleHook, MessageDispatcher, Page,
    Principal, ProcessContext, Processor, SecurityCheckContext, SecurityVoter, Vote,
};
use veyrheim_http::App;
use veyrheim_macros::{ApiResource, processor};

#[derive(Deserialize)]
struct ArchiveInput {
    reason: String,
}

#[derive(Serialize)]
struct ArchiveOutput {
    archived: bool,
    reason: String,
    previous_title: String,
}

/// Prevents non-admins from reassigning `owner_id` using `previous_data` in post-denormalize.
fn prevent_owner_change(ctx: &SecurityCheckContext<'_, Document>) -> bool {
    if ctx.user.is_some_and(|u| u.has_role("ROLE_ADMIN")) {
        return true;
    }
    match (ctx.object, ctx.previous_data) {
        (Some(new_doc), Some(prev_doc)) => new_doc.owner_id == prev_doc.owner_id,
        _ => true,
    }
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Document",
    path = "/documents",
    provider = DocStore,
    processor = DocStore,
    operations(
        get,
        get_collection,
        post(security = "is_authenticated()"),
        put(
            security = "is_granted('ROLE_ADMIN') or is_granted('DOC_EDIT', object)",
            security_post_denormalize_fn = prevent_owner_change,
            security_message = "You may not edit or reassign this document.",
        ),
        delete(security = "is_granted('ROLE_ADMIN')"),
        custom(
            name = "archive",
            method = "POST",
            path = "/documents/{id}/archive",
            provider = DocStore,
            processor = ArchiveDocProcessor,
            input = ArchiveInput,
            output = ArchiveOutput,
            security = "is_granted('ROLE_ADMIN')",
            status = 200,
        ),
    ),
)]
struct Document {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    title: String,
    #[api(read, write)]
    owner_id: String,
    #[api(read, write, security = "is_granted('ROLE_ADMIN')")]
    internal_note: String,
}

#[derive(ApiResource, Clone, Copy, Debug, PartialEq, Eq)]
#[api(
    crate = ::veyrheim_core,
    short_name = "DocState",
    path = "/doc-states",
    description = "Lifecycle states for documents.",
)]
enum DocState {
    Draft,
    InReview,
    Published,
}

#[derive(ApiResource, Default, Clone, Debug, Serialize)]
#[api(
    crate = ::veyrheim_core,
    short_name = "AuditJob",
    path = "/audit-jobs",
    operations(
        post(processor = AsyncDispatchProcessor<InMemoryQueue, AuditJob>, messenger),
    ),
)]
struct AuditJob {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    action: String,
}

#[derive(Default, Clone)]
struct DocStore {
    items: Arc<Mutex<BTreeMap<i32, Document>>>,
}

impl ItemProvider<Document> for DocStore {
    fn provide(
        &self,
        ctx: &ItemContext<Document>,
    ) -> impl Future<Output = Result<Option<Document>, ApiError>> + Send {
        std::future::ready(Ok(self.items.lock().expect("lock").get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<Document> for DocStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Document>,
    ) -> impl Future<Output = Result<Page<Document>, ApiError>> + Send {
        let items: Vec<Document> = self.items.lock().expect("lock").values().cloned().collect();
        let total = items.len() as u64;
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<Document> for DocStore {
    fn process(
        &self,
        mut doc: Document,
        ctx: &ProcessContext<Document>,
    ) -> impl Future<Output = Result<Option<Document>, ApiError>> + Send {
        let mut guard = self.items.lock().expect("lock");
        if ctx.operation().method == veyrheim_core::HttpMethod::Delete {
            guard.remove(&doc.id);
            return std::future::ready(Ok(None));
        }
        if ctx.previous_data().is_none() {
            let next_id = i32::try_from(guard.len()).unwrap_or(0) + 1;
            doc.id = next_id;
        }
        guard.insert(doc.id, doc.clone());
        std::future::ready(Ok(Some(doc)))
    }
}

#[processor(crate = ::veyrheim_core)]
impl Processor<Document, ArchiveInput, ArchiveOutput> for ArchiveDocProcessor {
    fn process(
        &self,
        input: ArchiveInput,
        ctx: &ProcessContext<Document>,
    ) -> impl Future<Output = Result<Option<ArchiveOutput>, ApiError>> + Send {
        let prev_title = ctx
            .previous_data()
            .map_or_else(String::new, |d| d.title.clone());
        std::future::ready(Ok(Some(ArchiveOutput {
            archived: true,
            reason: input.reason,
            previous_title: prev_title,
        })))
    }
}

/// Simple token authenticator: `"Bearer admin"` -> `ROLE_ADMIN`, `"Bearer alice"` -> `ROLE_USER`,
/// `"Bearer bob"` -> `ROLE_USER`, `"Bearer invalid"` -> 401.
struct TokenAuth;

impl Authenticator for TokenAuth {
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {
        let res = match request.bearer_token() {
            None => Ok(None),
            Some("admin") => Ok(Some(Principal::new(
                "admin",
                vec!["ROLE_ADMIN".into(), "ROLE_USER".into()],
            ))),
            Some("alice") => Ok(Some(Principal::new("alice", vec!["ROLE_USER".into()]))),
            Some("bob") => Ok(Some(Principal::new("bob", vec!["ROLE_USER".into()]))),
            Some(_) => Err(ApiError::unauthorized("Invalid bearer token.")),
        };
        std::future::ready(res)
    }
}

/// Custom voter allowing document owners to edit (`DOC_EDIT`).
struct DocOwnerVoter;

impl SecurityVoter for DocOwnerVoter {
    fn supports(&self, attribute: &str, resource_type: &'static str) -> bool {
        attribute == "DOC_EDIT" && resource_type == "Document"
    }

    fn vote(
        &self,
        _attribute: &str,
        subject: Option<&(dyn Any + Send + Sync)>,
        _previous: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> impl Future<Output = Vote> + Send {
        let decision = match (subject.and_then(|s| s.downcast_ref::<Document>()), user) {
            (Some(doc), Some(u)) if doc.owner_id == u.subject() => Vote::Granted,
            _ => Vote::Denied,
        };
        std::future::ready(decision)
    }
}

/// Records every lifecycle hook stage executed during a request.
#[derive(Clone, Default)]
struct StageRecorder {
    stages: Arc<Mutex<Vec<HookStage>>>,
}

impl LifecycleHook for StageRecorder {
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send {
        self.stages.lock().expect("lock").push(event.stage);
        std::future::ready(Ok(()))
    }
}

/// `ItemProvider` decorator counting reads without modifying `#[derive(ApiResource)]`.
struct CountingItemDecorator {
    inner: Arc<dyn ErasedItemProvider<Document, <Document as ApiResource>::UriVariables>>,
    reads: Arc<Mutex<usize>>,
}

impl ErasedItemProvider<Document, <Document as ApiResource>::UriVariables>
    for CountingItemDecorator
{
    fn provide_erased<'a>(
        &'a self,
        ctx: &'a ItemContext<Document>,
    ) -> BoxFuture<'a, Result<Option<Document>, ApiError>> {
        *self.reads.lock().expect("lock") += 1;
        self.inner.provide_erased(ctx)
    }
}

/// Processor decorator counting writes.
struct CountingProcDecorator {
    inner: Arc<
        dyn ErasedProcessor<Document, Document, Document, <Document as ApiResource>::UriVariables>,
    >,
    writes: Arc<Mutex<usize>>,
}

impl ErasedProcessor<Document, Document, Document, <Document as ApiResource>::UriVariables>
    for CountingProcDecorator
{
    fn process_erased<'a>(
        &'a self,
        data: Document,
        ctx: &'a ProcessContext<Document>,
    ) -> BoxFuture<'a, Result<Option<Document>, ApiError>> {
        *self.writes.lock().expect("lock") += 1;
        self.inner.process_erased(data, ctx)
    }
}

#[derive(Clone, Default)]
struct InMemoryQueue {
    messages: Arc<Mutex<Vec<AsyncMessage<Value>>>>,
}

impl MessageDispatcher for InMemoryQueue {
    fn dispatch(
        &self,
        message: AsyncMessage<Value>,
    ) -> impl Future<Output = Result<(), ApiError>> + Send {
        self.messages.lock().expect("lock").push(message);
        std::future::ready(Ok(()))
    }
}

async fn send(
    router: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> axum::response::Response {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(ACCEPT, "application/ld+json");
    if let Some(tok) = token {
        builder = builder.header(AUTHORIZATION, format!("Bearer {tok}"));
    }
    let req = if let Some(json_body) = body {
        builder
            .header(CONTENT_TYPE, "application/ld+json")
            .body(Body::from(json_body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    router.clone().oneshot(req).await.unwrap()
}

async fn read_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    serde_json::from_slice(&bytes).expect("valid json")
}

#[tokio::test]
async fn security_voters_post_denormalize_property_redaction_and_custom_typed_op() {
    let store = DocStore::default();
    let router = App::new()
        .authenticator(TokenAuth)
        .voter(DocOwnerVoter)
        .provider(store)
        .resource::<Document>()
        .build()
        .expect("build")
        .into_router();

    // 1. Anonymous POST -> 401 Unauthorized; invalid token -> 401 Unauthorized
    let resp = send(
        &router,
        Method::POST,
        "/documents",
        None,
        Some(json!({ "title": "Spec", "owner_id": "alice", "internal_note": "top secret" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = send(&router, Method::GET, "/documents", Some("invalid"), None).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 2. Authenticated `alice` creates doc -> 201 Created, `internal_note` redacted for non-admin
    let resp = send(
        &router,
        Method::POST,
        "/documents",
        Some("alice"),
        Some(json!({ "title": "Spec", "owner_id": "alice", "internal_note": "top secret" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = read_json(resp).await;
    assert_eq!(created["title"], "Spec");
    assert!(created.get("internal_note").is_none());

    // 3. Admin GET sees `internal_note`; anonymous/non-admin GET & collection hide it
    let admin_doc =
        read_json(send(&router, Method::GET, "/documents/1", Some("admin"), None).await).await;
    assert_eq!(admin_doc["internal_note"], "top secret");

    let user_col =
        read_json(send(&router, Method::GET, "/documents", Some("alice"), None).await).await;
    assert!(user_col["hydra:member"][0].get("internal_note").is_none());

    // 4. `bob` (non-owner) PUT -> 403 Forbidden from DocOwnerVoter with custom security_message
    let resp = send(
        &router,
        Method::PUT,
        "/documents/1",
        Some("bob"),
        Some(json!({ "title": "Hijacked", "owner_id": "alice", "internal_note": "x" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        read_json(resp).await["detail"],
        "You may not edit or reassign this document."
    );

    // 5. `alice` (owner) attempting to change `owner_id` -> blocked by security_post_denormalize_fn
    let resp = send(
        &router,
        Method::PUT,
        "/documents/1",
        Some("alice"),
        Some(json!({ "title": "Spec v2", "owner_id": "bob", "internal_note": "x" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // 6. `alice` keeping `owner_id` unchanged -> 200 OK
    let resp = send(
        &router,
        Method::PUT,
        "/documents/1",
        Some("alice"),
        Some(json!({ "title": "Spec v2", "owner_id": "alice", "internal_note": "x" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(read_json(resp).await["title"], "Spec v2");

    // 7. Custom operation POST /documents/1/archive (typed ArchiveInput -> ArchiveOutput)
    let resp = send(
        &router,
        Method::POST,
        "/documents/1/archive",
        Some("alice"),
        Some(json!({ "reason": "obsolete" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let resp = send(
        &router,
        Method::POST,
        "/documents/1/archive",
        Some("admin"),
        Some(json!({ "reason": "obsolete" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let archived = read_json(resp).await;
    assert_eq!(archived["@context"], "/contexts/Document");
    assert_eq!(archived["archived"], true);
    assert_eq!(archived["previous_title"], "Spec v2");
    assert_eq!(archived["reason"], "obsolete");
}

#[tokio::test]
async fn enum_resource_decorators_lifecycle_hooks_and_async_messenger() {
    let store = DocStore::default();
    let reads = Arc::new(Mutex::new(0usize));
    let writes = Arc::new(Mutex::new(0usize));
    let recorder = StageRecorder::default();
    let queue = InMemoryQueue::default();

    let reads_clone = Arc::clone(&reads);
    let writes_clone = Arc::clone(&writes);

    let router = App::new()
        .authenticator(TokenAuth)
        .hook(recorder.clone())
        .provider(store)
        .processor(AsyncDispatchProcessor::<InMemoryQueue, AuditJob>::new(
            queue.clone(),
        ))
        .decorate_item_provider::<Document, _>(move |inner| {
            Arc::new(CountingItemDecorator {
                inner,
                reads: Arc::clone(&reads_clone),
            })
        })
        .decorate_processor::<Document, _>(move |inner| {
            Arc::new(CountingProcDecorator {
                inner,
                writes: Arc::clone(&writes_clone),
            })
        })
        .resource::<Document>()
        .resource::<DocState>()
        .resource::<AuditJob>()
        .build()
        .expect("build")
        .into_router();

    // 1. Enum resource GET collection & item + 404 on unknown slug
    let col = read_json(send(&router, Method::GET, "/doc-states", None, None).await).await;
    assert_eq!(col["hydra:totalItems"], 3);
    assert_eq!(col["hydra:member"][1]["@id"], "/doc-states/in_review");
    assert_eq!(col["hydra:member"][1]["label"], "InReview");

    let item =
        read_json(send(&router, Method::GET, "/doc-states/published", None, None).await).await;
    assert_eq!(item["@id"], "/doc-states/published");
    assert_eq!(item["value"], "published");

    let missing = send(&router, Method::GET, "/doc-states/nonexistent", None, None).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    // 2. Lifecycle hooks + decorators fire in exact order on POST + GET
    recorder.stages.lock().expect("lock").clear();
    let resp = send(
        &router,
        Method::POST,
        "/documents",
        Some("admin"),
        Some(json!({ "title": "Hooked", "owner_id": "admin", "internal_note": "ok" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        *recorder.stages.lock().expect("lock"),
        vec![
            HookStage::PreRead,
            HookStage::PreDeserialize,
            HookStage::PreValidate,
            HookStage::PreProcess,
            HookStage::PostProcess,
        ]
    );
    assert_eq!(*writes.lock().expect("lock"), 1);

    let _ = send(&router, Method::GET, "/documents/1", Some("admin"), None).await;
    assert_eq!(*reads.lock().expect("lock"), 1);

    // 3. Async messenger operation returns 202 Accepted and enqueues AsyncMessage
    let resp = send(
        &router,
        Method::POST,
        "/audit-jobs",
        Some("admin"),
        Some(json!({ "action": "rebuild_index" })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let queued = queue.messages.lock().expect("lock");
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].resource_short_name, "AuditJob");
    assert_eq!(queued[0].data["action"], "rebuild_index");
    assert_eq!(queued[0].user.as_ref().unwrap().subject(), "admin");
}

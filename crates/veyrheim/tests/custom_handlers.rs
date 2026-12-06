//! Behavioral tests for `custom_handlers.rs`: typed DTO writes (`input` / `output`) and
//! `custom(...)` operations (collection GET, item GET, POST/PUT/PATCH/DELETE, security guards,
//! 400/403/404/415/422 error paths).

#![cfg(all(feature = "macros", feature = "http"))]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use http::header::{ACCEPT, AUTHORIZATION, CONTENT_LOCATION, CONTENT_TYPE, LOCATION};
use http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim::ApiResource;
use veyrheim::core::{
    ApiError, AuthRequest, Authenticator, CollectionContext, CollectionProvider, ItemContext,
    ItemProvider, Page, Principal, ProcessContext, Processor, SecurityCheckContext,
};
use veyrheim::http::App;

#[derive(Deserialize, Default, Debug)]
struct CreateArticleInput {
    title: String,
    body: String,
}

#[derive(Deserialize, Default, Debug)]
struct PatchArticleInput {
    title: Option<String>,
}

#[derive(Serialize, Debug)]
struct ArticleSummaryOutput {
    id: i32,
    slug: String,
}

#[derive(Serialize, Debug)]
struct DeleteReceiptOutput {
    deleted_id: i32,
    status: String,
}

fn require_editor(ctx: &SecurityCheckContext<'_, Article>) -> bool {
    ctx.user
        .is_some_and(|u| u.roles().iter().any(|r| r == "ROLE_EDITOR"))
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Article",
    path = "/articles",
    operations(
        post(
            input = CreateArticleInput,
            output = ArticleSummaryOutput,
            processor = CreateArticleProcessor,
            security_fn = require_editor,
        ),
        put(
            input = CreateArticleInput,
            provider = ArticleStore,
            processor = ReplaceArticleProcessor,
        ),
        patch(
            input = PatchArticleInput,
            provider = ArticleStore,
            processor = NoContentPatchArticleProcessor,
        ),
        custom(
            name = "featured_articles",
            method = "GET",
            path = "/articles/featured",
            provider = ArticleStore,
        ),
        custom(
            name = "inspect_article",
            method = "GET",
            path = "/articles/{id}/inspect",
            provider = ArticleStore,
        ),
        custom(
            name = "archive_article",
            method = "DELETE",
            path = "/articles/{id}/archive",
            provider = ArticleStore,
            processor = ArchiveArticleProcessor,
        ),
        custom(
            name = "purge_article",
            method = "DELETE",
            path = "/articles/{id}/purge",
            status = 200,
            output = DeleteReceiptOutput,
            provider = ArticleStore,
            processor = PurgeArticleProcessor,
        ),
    ),
)]
struct Article {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    title: String,
    #[api(read, write)]
    body: String,
}

#[derive(Default, Clone)]
struct SharedArticles {
    next_id: i32,
    items: BTreeMap<i32, Article>,
}

#[derive(Clone)]
struct ArticleStore {
    state: Arc<Mutex<SharedArticles>>,
}

impl ArticleStore {
    fn seeded() -> Self {
        let mut items = BTreeMap::new();
        items.insert(
            1,
            Article {
                id: 1,
                title: "First".to_owned(),
                body: "Hello world".to_owned(),
            },
        );
        Self {
            state: Arc::new(Mutex::new(SharedArticles { next_id: 2, items })),
        }
    }
}

impl ItemProvider<Article> for ArticleStore {
    fn provide(
        &self,
        ctx: &ItemContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        let guard = self.state.lock().expect("lock");
        std::future::ready(Ok(guard.items.get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<Article> for ArticleStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Article>,
    ) -> impl std::future::Future<Output = Result<Page<Article>, ApiError>> + Send {
        let guard = self.state.lock().expect("lock");
        let items: Vec<Article> = guard.items.values().cloned().collect();
        let total = items.len() as u64;
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

struct CreateArticleProcessor {
    store: ArticleStore,
}

impl Processor<Article, CreateArticleInput, ArticleSummaryOutput> for CreateArticleProcessor {
    fn process(
        &self,
        data: CreateArticleInput,
        _ctx: &ProcessContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<ArticleSummaryOutput>, ApiError>> + Send
    {
        if data.title.trim().is_empty() {
            return std::future::ready(Err(ApiError::custom(
                veyrheim::core::StatusCode::UNPROCESSABLE_ENTITY,
                "Unprocessable Entity",
                "title must not be empty",
            )));
        }
        let mut guard = self.store.state.lock().expect("lock");
        let id = guard.next_id;
        guard.next_id += 1;
        let slug = data.title.to_ascii_lowercase().replace(' ', "-");
        guard.items.insert(
            id,
            Article {
                id,
                title: data.title,
                body: data.body,
            },
        );
        std::future::ready(Ok(Some(ArticleSummaryOutput { id, slug })))
    }
}

struct ReplaceArticleProcessor {
    store: ArticleStore,
}

impl Processor<Article, CreateArticleInput, Article> for ReplaceArticleProcessor {
    fn process(
        &self,
        data: CreateArticleInput,
        ctx: &ProcessContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        let id = ctx.previous_data().map_or(0, |prev| prev.id);
        let updated = Article {
            id,
            title: data.title,
            body: data.body,
        };
        let mut guard = self.store.state.lock().expect("lock");
        guard.items.insert(id, updated.clone());
        std::future::ready(Ok(Some(updated)))
    }
}

struct NoContentPatchArticleProcessor {
    store: ArticleStore,
}

impl Processor<Article, PatchArticleInput, Article> for NoContentPatchArticleProcessor {
    fn process(
        &self,
        data: PatchArticleInput,
        ctx: &ProcessContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        let Some(prev) = ctx.previous_data() else {
            return std::future::ready(Ok(None));
        };
        let mut guard = self.store.state.lock().expect("lock");
        if let Some(title) = data.title {
            let mut updated = prev.clone();
            updated.title = title;
            guard.items.insert(prev.id, updated);
        }
        std::future::ready(Ok(None))
    }
}

struct ArchiveArticleProcessor {
    store: ArticleStore,
}

impl Processor<Article, (), Article> for ArchiveArticleProcessor {
    fn process(
        &self,
        _data: (),
        ctx: &ProcessContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        if let Some(prev) = ctx.previous_data() {
            self.store
                .state
                .lock()
                .expect("lock")
                .items
                .remove(&prev.id);
        }
        std::future::ready(Ok(None))
    }
}

struct PurgeArticleProcessor {
    store: ArticleStore,
}

impl Processor<Article, (), DeleteReceiptOutput> for PurgeArticleProcessor {
    fn process(
        &self,
        _data: (),
        ctx: &ProcessContext<Article>,
    ) -> impl std::future::Future<Output = Result<Option<DeleteReceiptOutput>, ApiError>> + Send
    {
        let deleted_id = ctx.previous_data().map_or(0, |prev| prev.id);
        self.store
            .state
            .lock()
            .expect("lock")
            .items
            .remove(&deleted_id);
        std::future::ready(Ok(Some(DeleteReceiptOutput {
            deleted_id,
            status: "purged".to_owned(),
        })))
    }
}

struct HeaderRoleAuth;

impl Authenticator for HeaderRoleAuth {
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl std::future::Future<Output = Result<Option<Principal>, ApiError>> + Send {
        let principal = request
            .header("authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|role| Principal::new("user-1", vec![role.to_owned()]));
        std::future::ready(Ok(principal))
    }
}

fn build_router() -> axum::Router {
    let store = ArticleStore::seeded();
    App::new()
        .authenticator(HeaderRoleAuth)
        .provider(store.clone())
        .processor(CreateArticleProcessor {
            store: store.clone(),
        })
        .processor(ReplaceArticleProcessor {
            store: store.clone(),
        })
        .processor(NoContentPatchArticleProcessor {
            store: store.clone(),
        })
        .processor(ArchiveArticleProcessor {
            store: store.clone(),
        })
        .processor(PurgeArticleProcessor { store })
        .resource::<Article>()
        .build()
        .expect("build app")
        .into_router()
}

async fn send(
    router: &axum::Router,
    method: Method,
    uri: &str,
    content_type: Option<&str>,
    auth: Option<&str>,
    body: Option<String>,
) -> (StatusCode, http::HeaderMap, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(ACCEPT, "application/ld+json");
    if let Some(ct) = content_type {
        builder = builder.header(CONTENT_TYPE, ct);
    }
    if let Some(a) = auth {
        builder = builder.header(AUTHORIZATION, a);
    }
    let req = builder
        .body(Body::from(body.unwrap_or_default()))
        .expect("request");
    let resp = router.clone().oneshot(req).await.expect("response");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("bytes");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json body")
    };
    (status, headers, json)
}

#[tokio::test]
async fn custom_collection_and_item_get_return_jsonld_and_404_for_missing() {
    let router = build_router();

    let (status, _, body) =
        send(&router, Method::GET, "/articles/featured", None, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["hydra:totalItems"], json!(1));
    assert_eq!(body["hydra:member"][0]["title"], json!("First"));

    let (status, _, body) = send(
        &router,
        Method::GET,
        "/articles/1/inspect",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["title"], json!("First"));
    assert_eq!(body["body"], json!("Hello world"));

    let (status, _, _) = send(
        &router,
        Method::GET,
        "/articles/999/inspect",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn typed_post_put_patch_cover_security_dto_io_and_error_codes() {
    let router = build_router();

    let (status, _, _) = send(
        &router,
        Method::POST,
        "/articles",
        Some("application/ld+json"),
        Some("Bearer ROLE_VIEWER"),
        Some(json!({"title": "Hello", "body": "World"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = send(
        &router,
        Method::POST,
        "/articles",
        Some("text/plain"),
        Some("Bearer ROLE_EDITOR"),
        Some(json!({"title": "Hello", "body": "World"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let (status, _, _) = send(
        &router,
        Method::POST,
        "/articles",
        Some("application/ld+json"),
        Some("Bearer ROLE_EDITOR"),
        Some("{not valid json".to_owned()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &router,
        Method::POST,
        "/articles",
        Some("application/ld+json"),
        Some("Bearer ROLE_EDITOR"),
        Some(json!({"title": "   ", "body": "World"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _, body) = send(
        &router,
        Method::POST,
        "/articles",
        Some("application/ld+json"),
        Some("Bearer ROLE_EDITOR"),
        Some(json!({"title": "Hello World", "body": "Body"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["id"], json!(2));
    assert_eq!(body["slug"], json!("hello-world"));

    let (status, headers, body) = send(
        &router,
        Method::PUT,
        "/articles/1",
        Some("application/ld+json"),
        None,
        Some(json!({"title": "Updated", "body": "New body"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["title"], json!("Updated"));
    assert!(headers.get(LOCATION).is_none());
    assert!(headers.get(CONTENT_LOCATION).is_none());

    let (status, _, _) = send(
        &router,
        Method::PUT,
        "/articles/999",
        Some("application/ld+json"),
        None,
        Some(json!({"title": "Nope", "body": "Nope"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &router,
        Method::PATCH,
        "/articles/1",
        Some("application/ld+json"),
        None,
        Some(json!({"title": "Patched"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let (status, _, body) = send(
        &router,
        Method::PATCH,
        "/articles/1",
        Some("application/merge-patch+json"),
        None,
        Some(json!({"title": "Patched"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null);
}

#[tokio::test]
async fn custom_delete_covers_204_no_content_and_200_with_custom_output_dto() {
    let router = build_router();

    let (status, _, body) = send(
        &router,
        Method::DELETE,
        "/articles/1/archive",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null);

    let (status, _, _) = send(
        &router,
        Method::DELETE,
        "/articles/1/archive",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &router,
        Method::POST,
        "/articles",
        Some("application/ld+json"),
        Some("Bearer ROLE_EDITOR"),
        Some(json!({"title": "To Purge", "body": "Temp"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, body) = send(
        &router,
        Method::DELETE,
        "/articles/2/purge",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deleted_id"], json!(2));
    assert_eq!(body["status"], json!("purged"));
}

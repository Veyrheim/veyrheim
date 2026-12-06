//! End-to-end integration tests: Hydra Entrypoint, `/contexts/*`, `/docs.jsonld`,
//! RFC 8288 `Link` headers, operation overrides (`status`, `deprecated`, `sunset`), JSON Schema
//! Draft 2020-12 endpoints, and Swagger UI / ReDoc / Scalar documentation UIs.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use http::header::{ACCEPT, CONTENT_TYPE, LINK, LOCATION};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use veyrheim_core::{
    ApiError, CollectionContext, CollectionProvider, Iri, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};
use veyrheim_http::{App, BuiltApp};
use veyrheim_jsonld::HYDRA_API_DOCS_LINK_REL;
use veyrheim_macros::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Publisher",
    path = "/publishers",
    types = ["https://schema.org/Organization"],
    operations(
        get(provider = PublisherStore),
        get_collection(provider = PublisherStore),
    ),
)]
struct Publisher {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write, iri = "https://schema.org/name")]
    name: String,
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Article",
    path = "/articles",
    types = ["https://schema.org/Article"],
    description = "An editorial article with operation overrides.",
    operations(
        get(
            provider = ArticleStore,
            deprecated = "Use /v2/articles/{id} instead.",
            sunset = "Sat, 31 Dec 2026 23:59:59 GMT",
        ),
        get_collection(provider = ArticleStore),
        post(processor = ArticleStore, status = 202),
        delete(provider = ArticleStore, processor = DeleteArticleProcessor, status = 200),
    ),
)]
struct Article {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write, iri = "https://schema.org/headline")]
    headline: String,
    #[api(read, write, iri = "https://schema.org/publisher")]
    publisher: Iri<Publisher>,
}

#[derive(Default, Clone)]
struct PublisherStore;

impl ItemProvider<Publisher> for PublisherStore {
    fn provide(
        &self,
        ctx: &ItemContext<Publisher>,
    ) -> impl Future<Output = Result<Option<Publisher>, ApiError>> + Send {
        std::future::ready(Ok(Some(Publisher {
            id: *ctx.id(),
            name: "Veyrheim Press".to_owned(),
        })))
    }
}

impl CollectionProvider<Publisher> for PublisherStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Publisher>,
    ) -> impl Future<Output = Result<Page<Publisher>, ApiError>> + Send {
        std::future::ready(Ok(Page::numbered(
            vec![Publisher {
                id: 1,
                name: "Veyrheim Press".to_owned(),
            }],
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            1,
        )))
    }
}

#[derive(Default, Clone)]
struct ArticleStore {
    items: Arc<Mutex<BTreeMap<i32, Article>>>,
}

impl ItemProvider<Article> for ArticleStore {
    fn provide(
        &self,
        ctx: &ItemContext<Article>,
    ) -> impl Future<Output = Result<Option<Article>, ApiError>> + Send {
        std::future::ready(Ok(self.items.lock().expect("lock").get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<Article> for ArticleStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Article>,
    ) -> impl Future<Output = Result<Page<Article>, ApiError>> + Send {
        let items: Vec<Article> = self.items.lock().expect("lock").values().cloned().collect();
        let total = items.len() as u64;
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<Article> for ArticleStore {
    fn process(
        &self,
        mut article: Article,
        _ctx: &ProcessContext<Article>,
    ) -> impl Future<Output = Result<Option<Article>, ApiError>> + Send {
        let mut guard = self.items.lock().expect("lock");
        let next_id = i32::try_from(guard.len()).unwrap_or(0) + 1;
        article.id = next_id;
        guard.insert(next_id, article.clone());
        std::future::ready(Ok(Some(article)))
    }
}

#[derive(Clone)]
struct DeleteArticleProcessor {
    items: Arc<Mutex<BTreeMap<i32, Article>>>,
}

impl Processor<Article> for DeleteArticleProcessor {
    fn process(
        &self,
        article: Article,
        _ctx: &ProcessContext<Article>,
    ) -> impl Future<Output = Result<Option<Article>, ApiError>> + Send {
        self.items.lock().expect("lock").remove(&article.id);
        std::future::ready(Ok(None))
    }
}

fn build_test_app() -> BuiltApp {
    let store = ArticleStore::default();
    let delete_proc = DeleteArticleProcessor {
        items: Arc::clone(&store.items),
    };

    let app = App::new()
        .provider(PublisherStore)
        .provider(store)
        .processor(delete_proc)
        .resource::<Publisher>()
        .resource::<Article>();

    #[cfg(feature = "openapi")]
    let app = app
        .openapi_info(
            veyrheim_openapi::OpenApiInfo::new("Editorial API", "1.0.0")
                .with_description("Hydra + OpenAPI 3.1 test suite")
                .with_bearer_jwt_auth("bearerAuth"),
        )
        .docs("/docs");

    #[cfg(feature = "redoc")]
    let app = app.redoc("/redoc");

    #[cfg(feature = "scalar")]
    let app = app.scalar("/scalar");

    app.build().expect("build app")
}

async fn get_path(router: &Router, uri: &str, accept: Option<&str>) -> axum::response::Response {
    let mut builder = Request::builder().method(Method::GET).uri(uri);
    if let Some(a) = accept {
        builder = builder.header(ACCEPT, a);
    }
    router
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn read_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    serde_json::from_slice(&bytes).expect("valid json")
}

#[cfg(any(feature = "redoc", feature = "scalar"))]
async fn read_text(response: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read body");
    String::from_utf8(bytes.to_vec()).expect("valid utf8")
}

fn assert_hydra_link_header(headers: &http::HeaderMap, expected_docs_path: &str) {
    let link = headers
        .get(LINK)
        .expect("Hydra Link header must be present")
        .to_str()
        .expect("valid header str");
    assert_eq!(
        link,
        format!("<{expected_docs_path}>; rel=\"{HYDRA_API_DOCS_LINK_REL}\"")
    );
}

#[tokio::test]
async fn hydra_entrypoint_contexts_and_api_documentation() {
    let built = build_test_app();
    assert_eq!(built.hydra_docs()["@type"], "hydra:ApiDocumentation");
    let router = built.into_router();

    // Entrypoint at GET /
    let resp = get_path(&router, "/", Some("application/ld+json")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");
    let entrypoint = read_json(resp).await;
    assert_eq!(entrypoint["@context"], "/contexts/Entrypoint");
    assert_eq!(entrypoint["@id"], "/");
    assert_eq!(entrypoint["@type"], "Entrypoint");
    assert_eq!(entrypoint["publisher"], "/publishers");
    assert_eq!(entrypoint["article"], "/articles");

    // Entrypoint enforces Accept negotiation (406 + Link header)
    let resp = get_path(&router, "/", Some("application/xml")).await;
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");

    // External @context documents
    for (path, check_key) in [
        ("/contexts/Entrypoint", "article"),
        ("/contexts/Article", "headline"),
        ("/contexts/Error", "title"),
        ("/contexts/ConstraintViolation", "violations"),
    ] {
        let resp = get_path(&router, path, Some("application/ld+json")).await;
        assert_eq!(resp.status(), StatusCode::OK, "GET {path}");
        assert_hydra_link_header(resp.headers(), "/docs.jsonld");
        let ctx_doc = read_json(resp).await;
        assert!(ctx_doc["@context"].get(check_key).is_some());
    }

    // Custom property IRIs & @type: @id on /contexts/Article
    let resp = get_path(&router, "/contexts/Article", None).await;
    let article_ctx = read_json(resp).await;
    assert_eq!(
        article_ctx["@context"]["headline"],
        "https://schema.org/headline"
    );
    assert_eq!(
        article_ctx["@context"]["publisher"],
        json!({ "@id": "https://schema.org/publisher", "@type": "@id" })
    );

    // Hydra ApiDocumentation at GET /docs.jsonld
    let resp = get_path(&router, "/docs.jsonld", Some("application/ld+json")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");
    let docs = read_json(resp).await;
    assert_eq!(docs["@type"], "hydra:ApiDocumentation");
    assert_eq!(docs["hydra:entrypoint"], "/");
    let classes = docs["hydra:supportedClass"].as_array().unwrap();
    let article_class = classes
        .iter()
        .find(|c| c["hydra:title"] == "Article")
        .expect("Article hydra:Class");
    let get_op = article_class["hydra:supportedOperation"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["hydra:method"] == "GET" && op["returns"] == "https://schema.org/Article")
        .expect("Article GET op");
    assert_eq!(get_op["owl:deprecated"], true);
}

#[tokio::test]
async fn operation_status_deprecation_sunset_and_link_headers() {
    let router = build_test_app().into_router();

    // POST /articles honors custom `status = 202` + Location + Link
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/articles")
                .header(ACCEPT, "application/ld+json")
                .header(CONTENT_TYPE, "application/ld+json")
                .body(Body::from(
                    json!({ "headline": "Hydra Is Alive", "publisher": "/publishers/1" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    assert_eq!(resp.headers().get(LOCATION).unwrap(), "/articles/1");
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");

    // GET /articles/1 emits Deprecation: true, Sunset, and Link
    let resp = get_path(&router, "/articles/1", Some("application/ld+json")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get("deprecation").unwrap(), "true");
    assert_eq!(
        resp.headers().get("sunset").unwrap(),
        "Sat, 31 Dec 2026 23:59:59 GMT"
    );
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");

    // DELETE /articles/1 honors custom `status = 200` + Link
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/articles/1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");

    // 404 error response also carries Hydra Link header
    let resp = get_path(&router, "/articles/999", None).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");
}

#[cfg(feature = "openapi")]
#[tokio::test]
async fn openapi_json_schema_redoc_and_scalar_routes() {
    let built = build_test_app();
    let schema = built
        .json_schema("Article", veyrheim_openapi::SchemaTarget::Item)
        .expect("Article JSON Schema");
    assert_eq!(
        schema["$schema"],
        veyrheim_openapi::JSON_SCHEMA_DRAFT_2020_12
    );
    let router = built.into_router();

    let resp = get_path(&router, "/docs.json", None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let openapi = read_json(resp).await;
    assert_eq!(openapi["openapi"], "3.1.0");
    assert_eq!(
        openapi["paths"]["/articles/{id}"]["get"]["deprecated"],
        true
    );
    assert!(openapi["paths"]["/articles"]["post"]["responses"]["202"].is_object());
    assert!(openapi["components"]["securitySchemes"]["bearerAuth"].is_object());

    let resp = get_path(&router, "/schemas/Article.json", None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/schema+json; charset=utf-8"
    );
    assert_hydra_link_header(resp.headers(), "/docs.jsonld");
    let schema_json = read_json(resp).await;
    assert_eq!(
        schema_json["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema_json["title"], "Article.jsonld");

    #[cfg(feature = "redoc")]
    {
        let resp = get_path(&router, "/redoc", None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let html = read_text(resp).await;
        assert!(html.to_lowercase().contains("redoc"));
        assert!(html.contains(r#"<script type="module">"#));
    }

    #[cfg(feature = "scalar")]
    {
        let resp = get_path(&router, "/scalar", None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(read_text(resp).await.to_lowercase().contains("scalar"));
    }
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "PrefixedItem",
    path = "/api/items",
    provider = PrefixedItemState,
    operations(get, get_collection),
)]
struct PrefixedItem {
    #[api(read, identifier)]
    id: i32,
    #[api(read)]
    label: String,
}

#[derive(Clone)]
struct PrefixedItemState;

impl ItemProvider<PrefixedItem, veyrheim_core::SingleId<i32>> for PrefixedItemState {
    fn provide(
        &self,
        ctx: &ItemContext<PrefixedItem, veyrheim_core::SingleId<i32>>,
    ) -> impl std::future::Future<Output = Result<Option<PrefixedItem>, ApiError>> + Send {
        std::future::ready(Ok((*ctx.id() == 1).then(|| PrefixedItem {
            id: 1,
            label: "Prefix Demo".to_owned(),
        })))
    }
}

impl CollectionProvider<PrefixedItem, ()> for PrefixedItemState {
    fn provide(
        &self,
        _ctx: &CollectionContext<PrefixedItem, ()>,
    ) -> impl std::future::Future<Output = Result<Page<PrefixedItem>, ApiError>> + Send {
        std::future::ready(Ok(Page::numbered(
            vec![PrefixedItem {
                id: 1,
                label: "Prefix Demo".to_owned(),
            }],
            1,
            30,
            1,
        )))
    }
}

#[tokio::test]
async fn prefixed_api_mounts_entrypoint_contexts_docs_and_schemas_under_prefix() {
    let builder = App::new()
        .prefix("/api")
        .provider(PrefixedItemState)
        .resource::<PrefixedItem>();
    #[cfg(feature = "openapi")]
    let builder = builder
        .openapi_info(veyrheim_openapi::OpenApiInfo::new("Prefixed API", "1.0.0"))
        .docs("/docs");

    let api_router = builder.build().expect("build prefixed app").into_router();
    let router = axum::Router::new()
        .route("/", axum::routing::get(|| async { "landing-ok" }))
        .merge(api_router);

    // `/` is now free for a web landing page
    let root = get_path(&router, "/", Some("text/html")).await;
    assert_eq!(root.status(), StatusCode::OK);
    assert_eq!(read_text(root).await, "landing-ok");

    // Hydra Entrypoint lives at `/api`
    let entry = get_path(&router, "/api", Some("application/ld+json")).await;
    assert_eq!(entry.status(), StatusCode::OK);
    assert_hydra_link_header(entry.headers(), "/api/docs.jsonld");
    let entry_json = read_json(entry).await;
    assert_eq!(entry_json["@id"], "/api");
    assert_eq!(entry_json["@context"], "/api/contexts/Entrypoint");
    assert_eq!(entry_json["prefixedItem"], "/api/items");

    // Item + 404 errors use `/api/contexts/*`
    let item = get_path(&router, "/api/items/1", Some("application/ld+json")).await;
    assert_eq!(item.status(), StatusCode::OK);
    assert_hydra_link_header(item.headers(), "/api/docs.jsonld");
    let item_json = read_json(item).await;
    assert_eq!(item_json["@context"], "/api/contexts/PrefixedItem");
    assert_eq!(item_json["@id"], "/api/items/1");

    let missing = get_path(&router, "/api/items/999", Some("application/ld+json")).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let missing_json = read_json(missing).await;
    assert_eq!(missing_json["@context"], "/api/contexts/Error");
    assert_eq!(missing_json["@id"], "/api/errors/404");

    // Context & Hydra docs live under `/api`
    let ctx = get_path(
        &router,
        "/api/contexts/PrefixedItem",
        Some("application/ld+json"),
    )
    .await;
    assert_eq!(ctx.status(), StatusCode::OK);
    let ctx_json = read_json(ctx).await;
    assert_eq!(ctx_json["@context"]["@vocab"], "/api/docs.jsonld#");

    let docs = get_path(&router, "/api/docs.jsonld", Some("application/ld+json")).await;
    assert_eq!(docs.status(), StatusCode::OK);
    let docs_json = read_json(docs).await;
    assert_eq!(docs_json["@id"], "/api/docs.jsonld");
    assert_eq!(docs_json["hydra:entrypoint"], "/api");

    #[cfg(feature = "openapi")]
    {
        let openapi = get_path(&router, "/api/docs.json", None).await;
        assert_eq!(openapi.status(), StatusCode::OK);
        let spec = read_json(openapi).await;
        assert!(spec["paths"]["/api"]["get"].is_object());
        assert!(spec["paths"]["/api/items"]["get"].is_object());

        let schema = get_path(&router, "/api/schemas/PrefixedItem.json", None).await;
        assert_eq!(schema.status(), StatusCode::OK);
        let schema_json = read_json(schema).await;
        assert_eq!(schema_json["$id"], "/api/schemas/PrefixedItem.json");
    }
}

#[cfg(feature = "openapi")]
mod openapi_customization_tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use veyrheim_macros::ApiDto;

    /// Login credentials payload.
    #[derive(Debug, Clone, Deserialize, veyrheim_core::garde::Validate, ApiDto)]
    #[api(crate = ::veyrheim_core)]
    struct DemoLoginInput {
        /// Customer email address.
        #[api(example = "ada@atelier.test")]
        #[garde(email)]
        email: String,
    }

    /// Issued session summary.
    #[derive(Debug, Clone, Serialize, ApiDto)]
    #[api(crate = ::veyrheim_core)]
    struct DemoSessionOutput {
        /// Signed bearer token.
        #[api(example = "eyJhbGciOiJIUzI1NiJ9...")]
        token: String,
    }

    /// Customer account profile.
    #[derive(ApiResource, Default, Clone, Debug)]
    #[api(
        crate = ::veyrheim_core,
        short_name = "Account",
        path = "/api/accounts",
        tag = "Accounts",
        operations(
            custom(
                name = "login_account",
                method = "POST",
                path = "/api/auth/login",
                processor = DemoAuthProcessor,
                input = DemoLoginInput,
                output = DemoSessionOutput,
                tag = "Authentication",
                summary = "Authenticate and obtain a bearer token",
                description = "Exchanges customer credentials for a signed JWT.",
                status = 200,
            ),
            custom(
                name = "current_session",
                method = "GET",
                path = "/api/auth/me",
                processor = DemoMeProcessor,
                output = DemoSessionOutput,
                security = "is_authenticated()",
                tag = "Authentication",
                summary = "Inspect the active session",
                status = 200,
            ),
        ),
    )]
    struct DemoAccount {
        /// Account identifier.
        #[api(read, identifier)]
        id: i32,
        /// Primary email address.
        #[api(read, write, example = "ada@atelier.test")]
        email: String,
    }

    struct DemoAuthProcessor;

    impl Processor<DemoAccount, DemoLoginInput, DemoSessionOutput, veyrheim_core::SingleId<i32>>
        for DemoAuthProcessor
    {
        fn process(
            &self,
            input: DemoLoginInput,
            _ctx: &ProcessContext<DemoAccount, veyrheim_core::SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<DemoSessionOutput>, ApiError>> + Send
        {
            std::future::ready(Ok(Some(DemoSessionOutput {
                token: format!("tok:{}", input.email),
            })))
        }
    }

    struct DemoMeProcessor;

    impl Processor<DemoAccount, (), DemoSessionOutput, veyrheim_core::SingleId<i32>>
        for DemoMeProcessor
    {
        fn process(
            &self,
            (): (),
            _ctx: &ProcessContext<DemoAccount, veyrheim_core::SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<DemoSessionOutput>, ApiError>> + Send
        {
            std::future::ready(Ok(Some(DemoSessionOutput {
                token: "active".to_owned(),
            })))
        }
    }

    #[allow(clippy::too_many_lines)]
    #[tokio::test]
    async fn openapi_emits_dto_schemas_security_requirements_metadata_and_customizer() {
        let built = App::new()
            .prefix("/api")
            .processor(DemoAuthProcessor)
            .processor(DemoMeProcessor)
            .resource::<DemoAccount>()
            .openapi_info(
                veyrheim_openapi::OpenApiInfo::new("Atelier Storefront API", "2.0.0")
                    .with_description("Customer-facing commerce API.")
                    .with_terms_of_service("https://atelier.test/terms")
                    .with_contact(
                        Some("Atelier Engineering"),
                        Some("https://atelier.test/developers"),
                        Some("api@atelier.test"),
                    )
                    .with_license("MIT", Some("https://opensource.org/licenses/MIT"))
                    .with_server("https://api.atelier.test", Some("Production"))
                    .with_tag("Authentication", Some("Sign-in and session endpoints."))
                    .with_entrypoint_tag("Discovery")
                    .with_bearer_jwt_auth("bearerAuth"),
            )
            .customize_openapi(|doc| {
                doc.info.title = "Atelier Storefront API (Customized)".to_owned();
            })
            .docs("/docs")
            .build()
            .expect("build customized app");

        let manifest = built.manifest();
        assert_eq!(
            manifest.openapi.as_ref().unwrap()["info"]["title"],
            "Atelier Storefront API (Customized)"
        );

        let router = built.into_router();

        let resp = get_path(&router, "/api/docs.json", None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let spec = read_json(resp).await;

        assert_eq!(spec["info"]["title"], "Atelier Storefront API (Customized)");
        assert_eq!(spec["info"]["termsOfService"], "https://atelier.test/terms");
        assert_eq!(spec["info"]["contact"]["email"], "api@atelier.test");
        assert_eq!(spec["info"]["license"]["name"], "MIT");
        assert_eq!(spec["servers"][0]["url"], "https://api.atelier.test");
        assert_eq!(spec["tags"][0]["name"], "Authentication");
        assert_eq!(spec["paths"]["/api"]["get"]["tags"][0], "Discovery");

        let login_op = &spec["paths"]["/api/auth/login"]["post"];
        assert_eq!(login_op["tags"][0], "Authentication");
        assert_eq!(
            login_op["description"],
            "Exchanges customer credentials for a signed JWT."
        );
        assert!(login_op.get("security").is_none());
        assert_eq!(
            login_op["requestBody"]["content"]["application/ld+json"]["schema"]["$ref"],
            "#/components/schemas/DemoLoginInput"
        );
        assert_eq!(
            login_op["responses"]["200"]["content"]["application/ld+json"]["schema"]["$ref"],
            "#/components/schemas/DemoSessionOutput"
        );
        assert_eq!(
            spec["components"]["schemas"]["DemoLoginInput"]["properties"]["email"]["description"],
            "Customer email address."
        );
        assert_eq!(
            spec["components"]["schemas"]["DemoLoginInput"]["properties"]["email"]["examples"][0],
            "ada@atelier.test"
        );

        let me_op = &spec["paths"]["/api/auth/me"]["get"];
        assert!(me_op.get("requestBody").is_none());
        assert_eq!(me_op["security"][0]["bearerAuth"], json!([]));
        assert_eq!(
            me_op["responses"]["200"]["content"]["application/ld+json"]["schema"]["$ref"],
            "#/components/schemas/DemoSessionOutput"
        );

        assert_eq!(
            spec["components"]["schemas"]["Account.jsonld"]["description"],
            "Customer account profile."
        );
        assert_eq!(
            spec["components"]["schemas"]["Account.jsonld"]["properties"]["email"]["description"],
            "Primary email address."
        );
        assert_eq!(
            spec["components"]["schemas"]["Account.jsonld"]["properties"]["email"]["examples"][0],
            "ada@atelier.test"
        );

        let bad_login = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/login")
                    .header(ACCEPT, "application/ld+json")
                    .header(CONTENT_TYPE, "application/ld+json")
                    .body(Body::from(json!({ "email": "not-an-email" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_login.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bad_json = read_json(bad_login).await;
        assert_eq!(bad_json["@type"], "ConstraintViolation");
        assert_eq!(bad_json["violations"][0]["propertyPath"], "email");

        let ok_login = router
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/login")
                    .header(ACCEPT, "application/ld+json")
                    .header(CONTENT_TYPE, "application/ld+json")
                    .body(Body::from(
                        json!({ "email": "ada@atelier.test" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_login.status(), StatusCode::OK);
        let ok_json = read_json(ok_login).await;
        assert_eq!(ok_json["token"], "tok:ada@atelier.test");
    }
}

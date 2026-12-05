//! In-memory data layer pipeline tests: validation groups, PUT, `Iri<T>` route validation,
//! camelCase name converter, named groups, sparse fieldsets, subresources, custom filters,
//! and partial/cursor pagination.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use http::header::{ACCEPT, CONTENT_TYPE};
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;
use veyrheim_core::{
    ApiError, CollectionContext, CollectionProvider, CustomFilter, FilterQueryParam, Iri,
    ItemContext, ItemProvider, Page, ProcessContext, Processor, QueryParams, ValidationContext,
    when_group,
};
use veyrheim_http::App;
use veyrheim_macros::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Author",
    path = "/authors",
    operations(get(provider = DummyAuthorProvider)),
)]
struct Author {
    #[api(read, identifier)]
    id: Uuid,
    #[api(read, write)]
    name: String,
}

struct DummyAuthorProvider;
impl ItemProvider<Author> for DummyAuthorProvider {
    fn provide(
        &self,
        _ctx: &ItemContext<Author>,
    ) -> impl Future<Output = Result<Option<Author>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

struct MinYearFilter;
impl CustomFilter for MinYearFilter {
    type Value = i32;

    fn query_parameters() -> &'static [FilterQueryParam] {
        &[FilterQueryParam {
            variable: "min_year",
            property: "publishedYear",
            required: false,
        }]
    }

    fn parse(query: &QueryParams) -> Result<Option<Self::Value>, ApiError> {
        query
            .get_one("min_year")?
            .map(|raw| {
                raw.parse::<i32>()
                    .map_err(|_| ApiError::bad_request("min_year must be an integer"))
            })
            .transpose()
    }
}

fn non_blank_on_create(val: &str) -> garde::Result {
    if val.trim().is_empty() {
        return Err(garde::Error::new("must not be blank on create"));
    }
    Ok(())
}

#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(context(ValidationContext))]
#[garde(allow_unvalidated)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Volume",
    path = "/volumes",
    name_converter = "camel_case",
    property_filter,
    pagination(items_per_page = 2, max_items_per_page = 10, client_items_per_page = true, client_partial = true, cursor = true),
    order(published_year = "asc"),
    custom_filter(name = "min_year", filter = MinYearFilter),
    operations(
        get(provider = VolumeStore, normalization_groups = ["vol:list", "vol:detail"]),
        get_collection(provider = VolumeStore, normalization_groups = ["vol:list"]),
        post(processor = VolumeStore, validation_groups = ["Default", "create"], normalization_groups = ["vol:list", "vol:detail"]),
        put(provider = VolumeStore, processor = VolumeStore, validation_groups = ["Default", "update"], normalization_groups = ["vol:list", "vol:detail"]),
        patch(provider = VolumeStore, processor = VolumeStore, validation_groups = ["Default", "update"], normalization_groups = ["vol:list", "vol:detail"]),
        subresource(
            name = "author_volumes",
            path = "/authors/{author_id}/volumes",
            uri_variables(author_id: Uuid),
            provider = AuthorVolumesProvider,
            normalization_groups = ["vol:list"],
        ),
    ),
)]
struct Volume {
    #[api(groups(read = ["vol:list", "vol:detail"]), identifier)]
    id: Uuid,
    #[api(groups(read = ["vol:list", "vol:detail"], write = ["vol:write"]), filter(search = "partial", case_insensitive), sortable)]
    #[garde(length(min = 2, max = 100))]
    #[garde(custom(when_group("create", non_blank_on_create)))]
    book_title: String,
    #[api(groups(read = ["vol:list", "vol:detail"], write = ["vol:write"]), filter(range), sortable)]
    #[garde(range(min = 1900, max = 2100))]
    published_year: i32,
    #[api(groups(read = ["vol:list", "vol:detail"], write = ["vol:write"]), filter(exact))]
    author: Iri<Author>,
    #[api(groups(read = ["vol:detail"], write = ["vol:write"]), filter(exists))]
    internal_notes: Option<String>,
}

#[derive(Clone, Default)]
struct VolumeStore {
    items: Arc<Mutex<BTreeMap<Uuid, Volume>>>,
}

impl ItemProvider<Volume> for VolumeStore {
    fn provide(
        &self,
        ctx: &ItemContext<Volume>,
    ) -> impl Future<Output = Result<Option<Volume>, ApiError>> + Send {
        let guard = self.items.lock().expect("lock");
        std::future::ready(Ok(guard.get(ctx.id()).cloned()))
    }
}

impl CollectionProvider<Volume> for VolumeStore {
    fn provide(
        &self,
        ctx: &CollectionContext<Volume>,
    ) -> impl Future<Output = Result<Page<Volume>, ApiError>> + Send {
        let guard = self.items.lock().expect("lock");
        let mut list: Vec<Volume> = guard.values().cloned().collect();

        if let Some(min_year) = ctx.filters().min_year {
            list.retain(|v| v.published_year >= min_year);
        }
        if let Some(search) = &ctx.filters().book_title {
            let needle = search.values[0].to_ascii_lowercase();
            list.retain(|v| v.book_title.to_ascii_lowercase().contains(&needle));
        }

        if let Some(cursor) = ctx.pagination().cursor() {
            let page = Page::cursor(
                list.into_iter().take(1).collect(),
                ctx.pagination().items_per_page(),
                Some(format!("{cursor}_next")),
                Some(cursor.to_owned()),
                None,
            );
            return std::future::ready(Ok(page));
        }

        if ctx.pagination().is_partial() {
            let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(1);
            let has_next = list.len() > limit;
            list.truncate(limit);
            return std::future::ready(Ok(Page::partial(
                list,
                ctx.pagination().page(),
                ctx.pagination().items_per_page(),
                has_next,
            )));
        }

        let total = list.len() as u64;
        std::future::ready(Ok(Page::numbered(
            list,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

impl Processor<Volume> for VolumeStore {
    fn process(
        &self,
        mut volume: Volume,
        ctx: &ProcessContext<Volume>,
    ) -> impl Future<Output = Result<Option<Volume>, ApiError>> + Send {
        let mut guard = self.items.lock().expect("lock");
        if let Some(prev) = ctx.previous_data() {
            volume.id = prev.id;
        } else {
            volume.id = Uuid::now_v7();
        }
        guard.insert(volume.id, volume.clone());
        std::future::ready(Ok(Some(volume)))
    }
}

struct AuthorVolumesProvider {
    items: Arc<Mutex<BTreeMap<Uuid, Volume>>>,
}

impl CollectionProvider<Volume, VolumeAuthorVolumesUriVariables> for AuthorVolumesProvider {
    fn provide(
        &self,
        ctx: &CollectionContext<Volume, VolumeAuthorVolumesUriVariables>,
    ) -> impl Future<Output = Result<Page<Volume>, ApiError>> + Send {
        let target_author = ctx.uri_variables().author_id;
        let guard = self.items.lock().expect("lock");
        let matched: Vec<Volume> = guard
            .values()
            .filter(|v| *v.author.id() == target_author)
            .cloned()
            .collect();
        let total = matched.len() as u64;
        std::future::ready(Ok(Page::numbered(
            matched,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

async fn read_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("bytes");
    serde_json::from_slice(&bytes).expect("json")
}

fn make_router() -> (axum::Router, VolumeStore) {
    let store = VolumeStore::default();
    let router = App::new()
        .provider(DummyAuthorProvider)
        .provider(store.clone())
        .provider(AuthorVolumesProvider {
            items: Arc::clone(&store.items),
        })
        .resource::<Author>()
        .resource::<Volume>()
        .build()
        .expect("build")
        .into_router();
    (router, store)
}

#[tokio::test]
async fn validation_groups_camel_case_iri_validation_and_put() {
    let (router, _) = make_router();
    let author_id = Uuid::now_v7();
    let author_iri = format!("/authors/{author_id}");

    // 1. Foreign IRI rejected with 400 before validation/processor
    let req = Request::builder()
        .method(Method::POST)
        .uri("/volumes")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(Body::from(
            json!({
                "bookTitle": "Dune",
                "publishedYear": 1965,
                "author": format!("/volumes/{author_id}")
            })
            .to_string(),
        ))
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 2. Validation fails with 422 ConstraintViolation and camelCase propertyPath
    let req = Request::builder()
        .method(Method::POST)
        .uri("/volumes")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(Body::from(
            json!({
                "bookTitle": "  ",
                "publishedYear": 1800,
                "author": author_iri
            })
            .to_string(),
        ))
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let err = read_json(resp).await;
    assert_eq!(err["@type"], "ConstraintViolation");
    let paths: Vec<&str> = err["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["propertyPath"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"bookTitle"));
    assert!(paths.contains(&"publishedYear"));

    // 3. Valid POST succeeds and includes detail group field (`internalNotes`)
    let req = Request::builder()
        .method(Method::POST)
        .uri("/volumes")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(Body::from(
            json!({
                "bookTitle": "Dune",
                "publishedYear": 1965,
                "author": format!("/authors/{author_id}"),
                "internalNotes": "First edition"
            })
            .to_string(),
        ))
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = read_json(resp).await;
    let vol_id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["bookTitle"], "Dune");
    assert_eq!(created["internalNotes"], "First edition");

    // 4. PUT replaces all writable fields while preserving non-writable `id`
    let req = Request::builder()
        .method(Method::PUT)
        .uri(format!("/volumes/{vol_id}"))
        .header(CONTENT_TYPE, "application/ld+json")
        .body(Body::from(
            json!({
                "bookTitle": "Dune Messiah",
                "publishedYear": 1969,
                "author": format!("/authors/{author_id}")
            })
            .to_string(),
        ))
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let replaced = read_json(resp).await;
    assert_eq!(replaced["id"], vol_id);
    assert_eq!(replaced["bookTitle"], "Dune Messiah");
    assert_eq!(replaced["internalNotes"], Value::Null);
}

#[tokio::test]
async fn groups_sparse_fieldsets_subresources_custom_filters_and_pagination_modes() {
    let (router, _) = make_router();
    let author_a = Uuid::now_v7();
    let author_b = Uuid::now_v7();

    for (title, year, author) in [
        ("Dune", 1965, author_a),
        ("Foundation", 1951, author_b),
        ("Hyperion", 1989, author_a),
    ] {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/volumes")
            .header(CONTENT_TYPE, "application/ld+json")
            .body(Body::from(
                json!({
                    "bookTitle": title,
                    "publishedYear": year,
                    "author": format!("/authors/{author}"),
                    "internalNotes": "Secret"
                })
                .to_string(),
            ))
            .unwrap();
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::CREATED
        );
    }

    // Collection uses vol:list group -> omits `internalNotes`, emits `hydra:search`
    let req = Request::builder()
        .uri("/volumes?min_year=1960")
        .header(ACCEPT, "application/ld+json")
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let col = read_json(resp).await;
    assert_eq!(col["hydra:totalItems"], 2);
    assert!(col["hydra:member"][0].get("internalNotes").is_none());
    assert!(col["hydra:search"]["hydra:template"].is_string());

    // Sparse fieldset keeps only bookTitle + JSON-LD metadata
    let req = Request::builder()
        .uri("/volumes?properties[]=bookTitle")
        .body(Body::empty())
        .unwrap();
    let col = read_json(router.clone().oneshot(req).await.unwrap()).await;
    let first = col["hydra:member"][0].as_object().unwrap();
    assert!(first.contains_key("bookTitle"));
    assert!(!first.contains_key("publishedYear"));

    // Subresource /authors/{author_id}/volumes filters by typed Uuid
    let req = Request::builder()
        .uri(format!("/authors/{author_a}/volumes"))
        .body(Body::empty())
        .unwrap();
    let sub = read_json(router.clone().oneshot(req).await.unwrap()).await;
    assert_eq!(sub["@id"], format!("/authors/{author_a}/volumes"));
    assert_eq!(sub["hydra:totalItems"], 2);

    // Invalid subresource UUID -> 400
    let req = Request::builder()
        .uri("/authors/not-a-uuid/volumes")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        router.clone().oneshot(req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // Partial pagination omits hydra:totalItems and includes hydra:next
    let req = Request::builder()
        .uri("/volumes?partial=true&itemsPerPage=1")
        .body(Body::empty())
        .unwrap();
    let partial = read_json(router.clone().oneshot(req).await.unwrap()).await;
    assert!(partial.get("hydra:totalItems").is_none());
    assert!(partial["hydra:view"]["hydra:next"].is_string());

    // Cursor pagination uses opaque cursor token in hydra:view
    let req = Request::builder()
        .uri("/volumes?cursor=tok1")
        .body(Body::empty())
        .unwrap();
    let cursor_col = read_json(router.oneshot(req).await.unwrap()).await;
    assert_eq!(
        cursor_col["hydra:view"]["hydra:next"],
        "/volumes?cursor=tok1_next"
    );
}

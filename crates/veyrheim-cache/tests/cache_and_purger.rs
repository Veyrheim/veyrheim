//! Tests for `veyrheim-cache`: ETag/If-None-Match, Last-Modified/If-Modified-Since, Cache-Tags
//! extraction, Varnish/Souin HTTP `BAN` purging, and `InvalidatingProcessorDecorator`.

use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::any;
use chrono::{TimeZone, Utc};
use serde_json::json;
use tokio::net::TcpListener;
use veyrheim_cache::{
    CachePurger, DEFAULT_BAN_HEADER, InMemoryCachePurger, InvalidatingProcessorDecorator,
    VarnishBanPurger, compute_strong_etag, extract_cache_tags, format_cache_control,
    format_http_date, format_vary, is_not_modified_since, matches_if_none_match,
};
use veyrheim_core::{
    ApiError, ApiResource, CacheHeadersConfig, Iri, ItemContext, ItemProvider, ProcessContext,
    Processor,
};
use veyrheim_macros::ApiResource;

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Writer",
    path = "/writers",
    operations(get(provider = WriterProvider)),
)]
struct Writer {
    #[api(read, identifier)]
    id: i32,
}

struct WriterProvider;
impl ItemProvider<Writer> for WriterProvider {
    fn provide(
        &self,
        _ctx: &ItemContext<Writer>,
    ) -> impl Future<Output = Result<Option<Writer>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Novel",
    path = "/novels",
    operations(
        get(provider = NovelProvider),
        post(processor = NovelProcessor),
        delete(provider = NovelProvider, processor = DeleteNovelProcessor),
    ),
)]
struct Novel {
    #[api(read, identifier)]
    id: i32,
    #[api(read, write)]
    title: String,
    #[api(read, write)]
    writer: Iri<Writer>,
}

struct NovelProvider;
impl ItemProvider<Novel> for NovelProvider {
    fn provide(
        &self,
        _ctx: &ItemContext<Novel>,
    ) -> impl Future<Output = Result<Option<Novel>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

struct NovelProcessor;
impl Processor<Novel> for NovelProcessor {
    fn process(
        &self,
        mut novel: Novel,
        _ctx: &ProcessContext<Novel>,
    ) -> impl Future<Output = Result<Option<Novel>, ApiError>> + Send {
        if novel.id == 0 {
            novel.id = 42;
        }
        std::future::ready(Ok(Some(novel)))
    }
}

struct DeleteNovelProcessor;
impl Processor<Novel> for DeleteNovelProcessor {
    fn process(
        &self,
        _novel: Novel,
        _ctx: &ProcessContext<Novel>,
    ) -> impl Future<Output = Result<Option<Novel>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

#[test]
fn etag_cache_control_vary_last_modified_and_cache_tags_extraction() {
    let body = json!({
        "@context": "/contexts/Novel",
        "@id": "/novels",
        "@type": "hydra:Collection",
        "hydra:member": [
            {
                "@id": "/novels/42",
                "@type": "Novel",
                "title": "Dune",
                "writer": "/writers/9"
            }
        ],
        "hydra:view": {
            "@id": "/novels?page=1",
            "@type": "hydra:PartialCollectionView"
        }
    });
    let bytes = serde_json::to_vec(&body).unwrap();
    let etag = compute_strong_etag(&bytes);
    assert!(matches_if_none_match(&etag, &etag));
    assert!(matches_if_none_match(&format!("\"old\", W/{etag}"), &etag));
    assert!(!matches_if_none_match("\"mismatch\"", &etag));

    let dt = Utc.with_ymd_and_hms(2026, 12, 5, 10, 30, 0).unwrap();
    let http_date = format_http_date(dt);
    assert!(is_not_modified_since(&http_date, dt));
    assert!(!is_not_modified_since("Sat, 05 Dec 2026 10:29:59 GMT", dt));

    let cfg = CacheHeadersConfig {
        max_age: Some(60),
        shared_max_age: Some(300),
        stale_while_revalidate: Some(30),
        stale_if_error: Some(600),
        public: Some(true),
        vary: &["Accept", "Authorization"],
        etag: true,
    };
    assert_eq!(
        format_cache_control(&cfg).as_deref(),
        Some("public, max-age=60, s-maxage=300, stale-while-revalidate=30, stale-if-error=600")
    );
    assert_eq!(format_vary(&cfg).as_deref(), Some("Accept, Authorization"));

    let tags = extract_cache_tags(&body);
    assert_eq!(tags, vec!["/novels", "/novels/42", "/writers/9"]);
}

#[tokio::test]
async fn varnish_ban_purger_sends_http_ban_request_with_escaped_regex() {
    let received: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let received_clone = Arc::clone(&received);

    let proxy = Router::new().fallback(any(move |method: Method, headers: HeaderMap| {
        let received = Arc::clone(&received_clone);
        async move {
            let regex = headers
                .get(DEFAULT_BAN_HEADER)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            received
                .lock()
                .expect("lock")
                .push((method.as_str().to_owned(), regex));
            StatusCode::OK
        }
    }));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, proxy).await.expect("serve");
    });

    let purger = VarnishBanPurger::new(vec![format!("http://{addr}")]);
    purger
        .purge(&["/novels".to_owned(), "/novels/42".to_owned()])
        .await
        .expect("ban purge");

    let calls = received.lock().expect("lock");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "BAN");
    assert_eq!(calls[0].1, "(^|,)(/novels|/novels/42)(,|$)");

    server.abort();
}

#[tokio::test]
async fn invalidating_processor_decorator_purges_item_collection_and_related_iris() {
    let purger = Arc::new(InMemoryCachePurger::new());
    purger.store(
        "GET:/novels",
        vec!["/novels".into(), "/novels/42".into()],
        b"cached".to_vec(),
    );
    purger.store("GET:/other", vec!["/other".into()], b"keep".to_vec());

    let create_dec = InvalidatingProcessorDecorator::new(NovelProcessor, Arc::clone(&purger));
    let post_op = &Novel::METADATA.operations[1];
    let ctx = ProcessContext::<Novel>::new(None, None, post_op, None);
    let saved = create_dec
        .process(
            Novel {
                id: 0,
                title: "Dune".to_owned(),
                writer: Iri::from_id(9),
            },
            &ctx,
        )
        .await
        .expect("create")
        .expect("some");

    assert!(purger.get("GET:/novels").is_none());
    assert!(purger.get("GET:/other").is_some());
    assert_eq!(
        purger.purged_batches()[0],
        vec!["/novels", "/novels/42", "/writers/9"]
    );

    let del_dec = InvalidatingProcessorDecorator::new(DeleteNovelProcessor, Arc::clone(&purger));
    let del_op = &Novel::METADATA.operations[2];
    let del_ctx = ProcessContext::<Novel>::new(None, Some(saved.clone()), del_op, None);
    let _ = del_dec.process(saved, &del_ctx).await.expect("delete");
    assert_eq!(
        purger.purged_batches()[1],
        vec!["/novels", "/novels/42", "/writers/9"]
    );
}

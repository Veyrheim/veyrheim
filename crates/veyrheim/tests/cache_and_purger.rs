//! Tests for `veyrheim-cache`: ETag/If-None-Match, Last-Modified/If-Modified-Since, Cache-Tags
//! extraction, Varnish/Souin HTTP `BAN` purging, and `InvalidatingProcessorDecorator`.

#![cfg(all(feature = "macros", feature = "cache"))]

use std::future::Future;
use std::sync::Arc;
#[cfg(feature = "varnish")]
use std::sync::Mutex;

#[cfg(feature = "varnish")]
use axum::Router;
#[cfg(feature = "varnish")]
use axum::http::{HeaderMap, Method, StatusCode};
#[cfg(feature = "varnish")]
use axum::routing::any;
use chrono::{TimeZone, Utc};
use serde_json::json;
#[cfg(feature = "varnish")]
use tokio::net::TcpListener;
use veyrheim::ApiResource;
use veyrheim::cache::{
    CacheError, CachePurger, ErasedCachePurger, ErasedInvalidatingDecorator, InMemoryCachePurger,
    InvalidatingProcessorDecorator, cache_invalidation_decorator, compute_strong_etag,
    compute_weak_etag, extract_cache_tags, format_cache_control, format_cache_tags,
    format_http_date, format_vary, is_not_modified_since, matches_if_none_match,
};
#[cfg(feature = "varnish")]
use veyrheim::cache::{DEFAULT_BAN_HEADER, VarnishBanPurger};
use veyrheim::core::{
    ApiError, CacheHeadersConfig, ErasedProcessor, Iri, ItemContext, ItemProvider, ProcessContext,
    Processor,
};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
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

#[cfg(feature = "varnish")]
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

#[test]
fn headers_edge_cases_and_tag_filtering() {
    let weak = compute_weak_etag(b"payload");
    assert!(weak.starts_with("W/\"") && weak.ends_with('"'));
    assert!(matches_if_none_match(
        &weak,
        &compute_strong_etag(b"payload")
    ));

    assert_eq!(format_cache_tags(&[]), None);
    assert_eq!(
        format_cache_tags(&["/novels".to_owned(), "/novels/1".to_owned()]).as_deref(),
        Some("/novels,/novels/1")
    );

    let private_cfg = CacheHeadersConfig {
        public: Some(false),
        max_age: Some(10),
        ..CacheHeadersConfig::DEFAULT
    };
    assert_eq!(
        format_cache_control(&private_cfg).as_deref(),
        Some("private, max-age=10")
    );
    assert_eq!(format_cache_control(&CacheHeadersConfig::DEFAULT), None);
    assert_eq!(
        format_vary(&CacheHeadersConfig {
            vary: &[],
            ..CacheHeadersConfig::DEFAULT
        }),
        None
    );

    let dt = Utc
        .with_ymd_and_hms(2026, 12, 5, 10, 30, 0)
        .unwrap()
        .checked_add_signed(chrono::TimeDelta::nanoseconds(999_999_999))
        .unwrap();
    assert!(!is_not_modified_since("not-a-date", dt));
    assert!(is_not_modified_since("Sat, 05 Dec 2026 10:30:00 GMT", dt));
    assert!(is_not_modified_since("Sat, 05 Dec 2026 10:30:01 GMT", dt));
    assert!(!is_not_modified_since("Sat, 05 Dec 2026 10:29:59 GMT", dt));

    let payload = json!({
        "@context": "/contexts/Novel",
        "@id": "/novels?page=2&sort=title",
        "meta_context": "/contexts/Novel",
        "nested_context": "/api/contexts/Novel",
        "docs": "/docs",
        "docs_jsonld": "/api/docs.jsonld",
        "docs_json": "/api/docs.json",
        "schema": "/schemas/Novel",
        "nested_schema": "/api/schemas/Novel",
        "not_iri": "/novels with space",
        "query_rel": "/novels/1?foo=bar",
        "valid_rel": "/writers/7"
    });
    assert_eq!(extract_cache_tags(&payload), vec!["/novels", "/writers/7"]);
}

#[cfg(feature = "varnish")]
#[test]
fn varnish_ban_regex_escapes_all_regex_metacharacters() {
    let raw = r"/items/a.b+c?d(e)f[g]h*i^j$k|l\m{n}".to_owned();
    let regex = VarnishBanPurger::build_ban_regex(&[raw]);
    assert_eq!(
        regex,
        r"(^|,)(/items/a\.b\+c\?d\(e\)f\[g\]h\*i\^j\$k\|l\\m\{n\})(,|$)"
    );
}

#[cfg(feature = "varnish")]
#[tokio::test]
async fn varnish_ban_purger_early_returns_custom_header_client_and_errors() {
    let empty_urls = VarnishBanPurger::new(vec![]);
    empty_urls
        .purge(&["/novels".to_owned()])
        .await
        .expect("empty proxy_urls is a no-op");

    let unreachable = VarnishBanPurger::new(vec!["http://127.0.0.1:1".to_owned()]);
    unreachable.purge(&[]).await.expect("empty iris is a no-op");

    let err = unreachable
        .purge(&["/novels".to_owned()])
        .await
        .expect_err("unreachable port should fail with Transport");
    assert!(matches!(err, CacheError::Transport(_)));

    let seen_header: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let seen_clone = Arc::clone(&seen_header);
    let proxy = Router::new().fallback(any(move |headers: HeaderMap| {
        let seen = Arc::clone(&seen_clone);
        async move {
            *seen.lock().expect("lock") = headers
                .get("X-Custom-Ban")
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            (StatusCode::FORBIDDEN, "denied")
        }
    }));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, proxy).await.expect("serve");
    });

    let purger = VarnishBanPurger::new(vec![format!("http://{addr}")])
        .with_ban_header("X-Custom-Ban")
        .with_client(reqwest::Client::new());

    let err = purger
        .purge(&["/novels/1".to_owned()])
        .await
        .expect_err("403 should return ProxyRejected");
    match err {
        CacheError::ProxyRejected { status, body } => {
            assert_eq!(status, 403);
            assert_eq!(body, "denied");
        }
        other => panic!("expected ProxyRejected, got {other:?}"),
    }
    assert_eq!(
        seen_header.lock().expect("lock").as_deref(),
        Some("(^|,)(/novels/1)(,|$)")
    );
    server.abort();
}

struct FailingPurger;
impl CachePurger for FailingPurger {
    fn purge(&self, _iris: &[String]) -> impl Future<Output = Result<(), CacheError>> + Send {
        std::future::ready(Err(CacheError::ProxyRejected {
            status: 502,
            body: "bad gateway".to_owned(),
        }))
    }
}

#[tokio::test]
async fn decorators_respect_fail_open_and_erased_factory() {
    let post_op = &Novel::METADATA.operations[1];
    let ctx = ProcessContext::<Novel>::new(None, None, post_op, None);
    let novel = Novel {
        id: 0,
        title: "Foundation".to_owned(),
        writer: Iri::from_id(3),
    };

    let failing = Arc::new(FailingPurger);
    let strict = InvalidatingProcessorDecorator::new(NovelProcessor, Arc::clone(&failing));
    assert!(strict.process(novel.clone(), &ctx).await.is_err());

    let lenient =
        InvalidatingProcessorDecorator::new(NovelProcessor, Arc::clone(&failing)).fail_open(true);
    let saved = lenient
        .process(novel.clone(), &ctx)
        .await
        .expect("fail_open succeeds")
        .expect("some");
    assert_eq!(saved.id, 42);

    let inner: Arc<dyn ErasedProcessor<Novel, Novel, Novel, <Novel as ApiResource>::UriVariables>> =
        Arc::new(NovelProcessor);
    let erased_purger: Arc<dyn ErasedCachePurger> = failing;

    let erased_strict =
        ErasedInvalidatingDecorator::new(Arc::clone(&inner), Arc::clone(&erased_purger), false);
    assert!(erased_strict.process(novel.clone(), &ctx).await.is_err());

    let erased_lenient = ErasedInvalidatingDecorator::new(Arc::clone(&inner), erased_purger, true);
    let saved_erased = erased_lenient
        .process(novel.clone(), &ctx)
        .await
        .expect("erased fail_open succeeds")
        .expect("some");
    assert_eq!(saved_erased.id, 42);

    let mem_purger = Arc::new(InMemoryCachePurger::new());
    let factory = cache_invalidation_decorator::<Novel, _>(Arc::clone(&mem_purger));
    let wrapped = factory(inner);
    let _ = wrapped
        .process_erased(novel, &ctx)
        .await
        .expect("wrapped processor succeeds");
    assert_eq!(
        mem_purger.purged_tags(),
        vec!["/novels", "/novels/42", "/writers/3"]
    );
    mem_purger.clear();
    assert_eq!(mem_purger.purged_tags(), Vec::<String>::new());
}

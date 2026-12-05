//! Real HTTP + SQLite integration tests for Phase 5 Bookstore features:
//! - HTTP caching (`ETag`, `Cache-Control`, `Vary`, `Cache-Tags`, `If-None-Match` -> `304`)
//! - Live HTTP Mercure hub publishing (`HttpMercurePublisher` + `Link: <hub>; rel="mercure"`)
//! - Live HTTP Varnish/Souin `BAN` IRI cache invalidation (`VarnishBanPurger`)

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method};
use axum::routing::{any, post};
use bookstore::auth::DEFAULT_JWT_SECRET;
use reqwest::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, LINK, VARY};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use veyrheim::cache::{DEFAULT_BAN_HEADER, VarnishBanPurger};
use veyrheim::mercure::HttpMercurePublisher;

async fn spawn_mock_hub_and_varnish() -> (
    String,
    String,
    Arc<Mutex<Vec<String>>>,
    Arc<Mutex<Vec<(String, String)>>>,
    tokio::task::JoinHandle<()>,
) {
    let hub_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let ban_calls: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));

    let hub_clone = Arc::clone(&hub_bodies);
    let ban_clone = Arc::clone(&ban_calls);

    let mock_router = Router::new()
        .route(
            "/.well-known/mercure",
            post(move |body: Bytes| {
                let hub_clone = Arc::clone(&hub_clone);
                async move {
                    hub_clone
                        .lock()
                        .expect("lock")
                        .push(String::from_utf8_lossy(&body).into_owned());
                    (axum::http::StatusCode::OK, "urn:uuid:event-1")
                }
            }),
        )
        .route(
            "/varnish",
            any(move |method: Method, headers: HeaderMap| {
                let ban_clone = Arc::clone(&ban_clone);
                async move {
                    let regex = headers
                        .get(DEFAULT_BAN_HEADER)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_owned();
                    ban_clone
                        .lock()
                        .expect("lock")
                        .push((method.as_str().to_owned(), regex));
                    axum::http::StatusCode::OK
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, mock_router).await.expect("serve");
    });

    (
        format!("http://{addr}/.well-known/mercure"),
        format!("http://{addr}/varnish"),
        hub_bodies,
        ban_calls,
        handle,
    )
}

async fn spawn_realtime_bookstore(
    hub_url: &str,
    varnish_url: String,
) -> (String, tokio::task::JoinHandle<()>) {
    let db = bookstore::setup_database("sqlite::memory:")
        .await
        .expect("setup db");
    bookstore::seed_sample_data(&db).await.expect("seed");
    let publisher = HttpMercurePublisher::with_hs256_secret(hub_url, "bookstore-mercure-secret");
    let purger = VarnishBanPurger::new(vec![varnish_url]);
    let router =
        bookstore::build_app_with_realtime(&db, DEFAULT_JWT_SECRET, hub_url, publisher, purger)
            .expect("build bookstore")
            .into_router();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn bookstore_http_caching_304_live_mercure_and_varnish_ban_over_real_http() {
    let (hub_url, varnish_url, hub_bodies, ban_calls, mock_server) =
        spawn_mock_hub_and_varnish().await;
    let (base, api_server) = spawn_realtime_bookstore(&hub_url, varnish_url).await;
    let client = Client::new();

    // 1. GET /api/books emits Cache-Control, Vary, ETag, Cache-Tags, and both Hydra + Mercure Link
    let resp = client
        .get(format!("{base}/api/books"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("books");
    assert_eq!(resp.status(), StatusCode::OK);
    let col_etag = resp
        .headers()
        .get(ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        resp.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=30, s-maxage=120, stale-while-revalidate=60"
    );
    assert_eq!(resp.headers().get(VARY).unwrap(), "Accept, Authorization");
    let cache_tags = resp.headers().get("cache-tags").unwrap().to_str().unwrap();
    assert!(cache_tags.contains("/api/books"));
    assert!(cache_tags.contains("/api/authors/"));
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
    assert!(links.iter().any(|l| l.contains(r#"rel="mercure""#)));
    let col_json: Value = resp.json().await.expect("json");
    let dune_iri = col_json["hydra:member"][0]["@id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 2. Conditional GET /api/books with If-None-Match -> 304 Not Modified
    let resp = client
        .get(format!("{base}/api/books"))
        .header(ACCEPT, "application/ld+json")
        .header(IF_NONE_MATCH, &col_etag)
        .send()
        .await
        .expect("304");
    assert_eq!(resp.status(), StatusCode::NOT_MODIFIED);

    // 3. PATCH /api/books/{id} publishes to live HTTP Mercure hub AND sends Varnish BAN
    let resp = client
        .patch(format!("{base}{dune_iri}"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(json!({ "title": "Dune (Collector's Edition)" }).to_string())
        .send()
        .await
        .expect("patch");
    assert_eq!(resp.status(), StatusCode::OK);

    {
        let hub_events = hub_bodies.lock().expect("lock");
        assert_eq!(hub_events.len(), 1);
        assert!(hub_events[0].contains("Collector"));
    }

    {
        let bans = ban_calls.lock().expect("lock");
        assert_eq!(bans.len(), 1);
        assert_eq!(bans[0].0, "BAN");
        assert!(bans[0].1.contains("/api/books"));
        assert!(bans[0].1.contains(&dune_iri));
    }

    // 4. Subsequent GET /api/books with stale ETag returns 200 OK + fresh ETag
    let resp = client
        .get(format!("{base}/api/books"))
        .header(ACCEPT, "application/ld+json")
        .header(IF_NONE_MATCH, &col_etag)
        .send()
        .await
        .expect("refetch");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_ne!(
        resp.headers().get(ETAG).unwrap().to_str().unwrap(),
        col_etag
    );

    api_server.abort();
    mock_server.abort();
}

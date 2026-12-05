//! Real HTTP integration tests for the Bookstore example backed by SQLite in-memory.

use reqwest::header::{ACCEPT, CONTENT_LOCATION, CONTENT_TYPE, LOCATION};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;

async fn spawn_bookstore() -> (String, tokio::task::JoinHandle<()>) {
    let db = bookstore::setup_database("sqlite::memory:")
        .await
        .expect("setup sqlite memory db");
    let router = bookstore::build_app(&db)
        .expect("build bookstore app")
        .into_router();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });

    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn book_full_crud_and_hydra_pagination_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    // 1. POST /books -> 201 Created + Location + Content-Location + JSON-LD snapshot
    let resp = client
        .post(format!("{base}/books"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(
            json!({
                "title": "Dune",
                "price": "19.99",
                "summary": "Desert planet epic",
                "published_year": 1965
            })
            .to_string(),
        )
        .send()
        .await
        .expect("post dune");

    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    assert_eq!(resp.headers().get(LOCATION).unwrap(), "/books/1");
    assert_eq!(resp.headers().get(CONTENT_LOCATION).unwrap(), "/books/1");
    let created: Value = resp.json().await.expect("json");
    insta::assert_json_snapshot!("bookstore_created_book", created);

    // Insert 2 more books to test pagination.
    for (title, price, year) in [("Foundation", "15.50", 1951), ("Hyperion", "17.25", 1989)] {
        let resp = client
            .post(format!("{base}/books"))
            .header(CONTENT_TYPE, "application/ld+json")
            .body(
                json!({
                    "title": title,
                    "price": price,
                    "published_year": year
                })
                .to_string(),
            )
            .send()
            .await
            .expect("post extra book");
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // 2. GET /books?page=1&itemsPerPage=2 -> hydra:Collection snapshot
    let resp = client
        .get(format!("{base}/books?page=1&itemsPerPage=2"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get collection");
    assert_eq!(resp.status(), StatusCode::OK);
    let collection: Value = resp.json().await.expect("json");
    insta::assert_json_snapshot!("bookstore_books_collection_page1", collection);

    // 3. PATCH /books/1 with application/merge-patch+json (updates price, clears summary)
    let resp = client
        .patch(format!("{base}/books/1"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(r#"{"price": "24.99", "summary": null}"#)
        .send()
        .await
        .expect("patch book");
    assert_eq!(resp.status(), StatusCode::OK);
    let patched: Value = resp.json().await.expect("json");
    assert_eq!(patched["title"], "Dune");
    assert_eq!(patched["price"], "24.99");
    assert_eq!(patched["summary"], Value::Null);
    assert_eq!(patched["published_year"], 1965);

    // 4. GET /books/1 confirms persistence in SQLite
    let resp = client
        .get(format!("{base}/books/1"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get book");
    assert_eq!(resp.status(), StatusCode::OK);
    let fetched: Value = resp.json().await.expect("json");
    assert_eq!(fetched["price"], "24.99");
    assert_eq!(fetched["summary"], Value::Null);

    // 5. DELETE /books/1 -> 204, then GET /books/1 -> 404 Hydra error
    let resp = client
        .delete(format!("{base}/books/1"))
        .send()
        .await
        .expect("delete book");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let resp = client
        .get(format!("{base}/books/1"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get deleted book");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let err: Value = resp.json().await.expect("json");
    assert_eq!(err["@type"], "hydra:Error");
    assert_eq!(err["status"], 404);

    server.abort();
}

#[tokio::test]
async fn strict_content_negotiation_errors_and_openapi_docs_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    // Accept: application/xml -> 406 Not Acceptable (Hydra error)
    let resp = client
        .get(format!("{base}/books"))
        .header(ACCEPT, "application/xml")
        .send()
        .await
        .expect("get xml");
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "hydra:Error");
    assert_eq!(body["status"], 406);

    // POST with Content-Type: application/json -> 415 Unsupported Media Type
    let resp = client
        .post(format!("{base}/books"))
        .header(CONTENT_TYPE, "application/json")
        .body(r#"{"title":"Wrong","price":"1.00","published_year":2026}"#)
        .send()
        .await
        .expect("post plain json");
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "hydra:Error");
    assert_eq!(body["status"], 415);

    // Invalid pagination query -> 400 Bad Request
    let resp = client
        .get(format!("{base}/books?itemsPerPage=9999"))
        .send()
        .await
        .expect("get invalid pagination");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "hydra:Error");
    assert_eq!(body["status"], 400);

    // OpenAPI 3.1 JSON at /docs.json
    let resp = client
        .get(format!("{base}/docs.json"))
        .send()
        .await
        .expect("get openapi");
    assert_eq!(resp.status(), StatusCode::OK);
    let spec: Value = resp.json().await.expect("json");
    assert_eq!(spec["openapi"], "3.1.0");
    assert_eq!(spec["info"]["title"], "Bookstore API");
    assert!(spec["paths"]["/books"]["get"].is_object());
    assert!(spec["paths"]["/books/{id}"]["delete"].is_object());

    // Swagger UI HTML at /docs/
    let resp = client
        .get(format!("{base}/docs/"))
        .send()
        .await
        .expect("get swagger ui");
    assert_eq!(resp.status(), StatusCode::OK);
    let html = resp.text().await.expect("html");
    assert!(html.to_ascii_lowercase().contains("swagger"));

    server.abort();
}

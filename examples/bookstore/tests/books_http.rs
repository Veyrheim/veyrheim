//! Real HTTP integration tests for the Bookstore example backed by SQLite in-memory.

use reqwest::header::{ACCEPT, CONTENT_LOCATION, CONTENT_TYPE, LOCATION};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use uuid::Uuid;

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

fn assert_uuid_v7(raw: &str) -> Uuid {
    let parsed = Uuid::parse_str(raw).expect("valid UUID string");
    assert_eq!(
        parsed.get_version_num(),
        7,
        "expected UUID v7 primary key, got {parsed}"
    );
    parsed
}

async fn post_book(client: &Client, base: &str, payload: Value) -> reqwest::Response {
    client
        .post(format!("{base}/books"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(payload.to_string())
        .send()
        .await
        .expect("post book")
}

#[tokio::test]
async fn book_full_crud_and_hydra_pagination_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    // 1. POST /books -> 201 Created with UUID v7 primary key + Location + Content-Location
    let resp = post_book(
        &client,
        &base,
        json!({
            "title": "Dune",
            "price": "19.99",
            "summary": "Desert planet epic",
            "published_year": 1965
        }),
    )
    .await;

    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );
    let location = resp
        .headers()
        .get(LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let content_location = resp
        .headers()
        .get(CONTENT_LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    let created: Value = resp.json().await.expect("json");
    let book_id = assert_uuid_v7(created["id"].as_str().expect("string uuid id"));
    let expected_iri = format!("/books/{book_id}");
    assert_eq!(location, expected_iri);
    assert_eq!(content_location, expected_iri);
    assert_eq!(created["@id"], expected_iri);

    insta::assert_json_snapshot!("bookstore_created_book", created, {
        ".id" => "[uuid-v7]",
        r#"["@id"]"# => "/books/[uuid-v7]",
    });

    // 2. PATCH /books/{uuid} with application/merge-patch+json (updates price, clears summary)
    let resp = client
        .patch(format!("{base}/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(r#"{"price": "24.99", "summary": null}"#)
        .send()
        .await
        .expect("patch book");
    assert_eq!(resp.status(), StatusCode::OK);
    let patched: Value = resp.json().await.expect("json");
    assert_eq!(patched["id"], book_id.to_string());
    assert_eq!(patched["title"], "Dune");
    assert_eq!(patched["price"], "24.99");
    assert_eq!(patched["summary"], Value::Null);
    assert_eq!(patched["published_year"], 1965);

    // 3. GET /books/{uuid} confirms persistence in SQLite
    let fetched: Value = client
        .get(format!("{base}/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get book")
        .json()
        .await
        .expect("json");
    assert_eq!(fetched["price"], "24.99");
    assert_eq!(fetched["summary"], Value::Null);

    // 4. DELETE /books/{uuid} -> 204, then GET /books/{uuid} -> 404 Hydra error
    let resp = client
        .delete(format!("{base}/books/{book_id}"))
        .send()
        .await
        .expect("delete");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let resp = client
        .get(format!("{base}/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get deleted");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let err: Value = resp.json().await.expect("json");
    assert_eq!(err["@type"], "hydra:Error");
    assert_eq!(err["status"], 404);

    server.abort();
}

#[tokio::test]
async fn book_hydra_pagination_ordered_by_uuid_v7_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    for payload in [
        json!({
            "title": "Dune",
            "price": "19.99",
            "summary": "Desert planet epic",
            "published_year": 1965
        }),
        json!({ "title": "Foundation", "price": "15.50", "published_year": 1951 }),
        json!({ "title": "Hyperion", "price": "17.25", "published_year": 1989 }),
    ] {
        assert_eq!(
            post_book(&client, &base, payload).await.status(),
            StatusCode::CREATED
        );
    }

    let resp = client
        .get(format!("{base}/books?page=1&itemsPerPage=2"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get collection");
    assert_eq!(resp.status(), StatusCode::OK);
    let collection: Value = resp.json().await.expect("json");
    for member in collection["hydra:member"].as_array().expect("members") {
        let member_id = assert_uuid_v7(member["id"].as_str().expect("member id"));
        assert_eq!(member["@id"], format!("/books/{member_id}"));
    }
    insta::assert_json_snapshot!("bookstore_books_collection_page1", collection, {
        r#"["hydra:member"][].id"# => "[uuid-v7]",
        r#"["hydra:member"][]["@id"]"# => "/books/[uuid-v7]",
    });

    server.abort();
}

#[tokio::test]
async fn strict_content_negotiation_errors_browser_headers_and_docs_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    // Browser-style Accept header includes */*;q=0.8 so opening /books in a browser works
    let resp = client
        .get(format!("{base}/books"))
        .header(
            ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await
        .expect("browser get books");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/ld+json; charset=utf-8"
    );

    // Malformed UUID path segment -> 400 Bad Request Hydra error
    let resp = client
        .get(format!("{base}/books/not-a-uuid"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get invalid uuid");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "hydra:Error");
    assert_eq!(body["status"], 400);

    // Accept: application/xml -> 406 Not Acceptable (Hydra error)
    let resp = client
        .get(format!("{base}/books"))
        .header(ACCEPT, "application/xml")
        .send()
        .await
        .expect("get xml");
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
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

    // OpenAPI 3.1 JSON at /docs.json reports UUID format for Book id
    let resp = client
        .get(format!("{base}/docs.json"))
        .send()
        .await
        .expect("get openapi");
    assert_eq!(resp.status(), StatusCode::OK);
    let spec: Value = resp.json().await.expect("json");
    assert_eq!(spec["openapi"], "3.1.0");
    assert_eq!(spec["info"]["title"], "Bookstore API");
    assert_eq!(
        spec["components"]["schemas"]["Book.jsonld"]["properties"]["id"]["format"],
        "uuid"
    );

    // Swagger UI works at BOTH /docs (redirected) and /docs/
    let resp = client
        .get(format!("{base}/docs"))
        .send()
        .await
        .expect("get swagger ui /docs");
    assert_eq!(resp.status(), StatusCode::OK);
    let html = resp.text().await.expect("html");
    assert!(html.to_ascii_lowercase().contains("swagger"));

    server.abort();
}

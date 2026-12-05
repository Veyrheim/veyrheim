//! Real HTTP integration tests for the Bookstore example (`Author`, `Book`, `Review`) backed by
//! SQLite in-memory.

use reqwest::header::{ACCEPT, CONTENT_LOCATION, CONTENT_TYPE, LINK, LOCATION};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use uuid::Uuid;

async fn spawn_bookstore() -> (String, tokio::task::JoinHandle<()>) {
    let db = bookstore::setup_database("sqlite::memory:")
        .await
        .expect("setup sqlite memory db");
    let router = bookstore::build_router(&db).expect("build bookstore router");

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

async fn post_jsonld(client: &Client, url: &str, payload: Value) -> reqwest::Response {
    client
        .post(url)
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(payload.to_string())
        .send()
        .await
        .expect("post")
}

async fn create_author(client: &Client, base: &str, name: &str) -> (Uuid, String) {
    let resp = post_jsonld(
        client,
        &format!("{base}/api/authors"),
        json!({ "name": name }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let body: Value = resp.json().await.expect("json");
    let id = assert_uuid_v7(body["id"].as_str().expect("author uuid"));
    (id, format!("/api/authors/{id}"))
}

#[tokio::test]
async fn book_crud_put_patch_and_iri_validation_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();
    let (_, author_iri) = create_author(&client, &base, "Frank Herbert").await;

    // 1. POST /api/books -> 201 Created with UUID v7 primary key + Location + Content-Location
    let resp = post_jsonld(
        &client,
        &format!("{base}/api/books"),
        json!({
            "title": "Dune",
            "price": "19.99",
            "summary": "Desert planet epic",
            "published_year": 1965,
            "author": author_iri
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
    let book_id = assert_uuid_v7(created["id"].as_str().expect("book uuid"));
    let expected_iri = format!("/api/books/{book_id}");
    assert_eq!(location, expected_iri);
    assert_eq!(content_location, expected_iri);
    assert_eq!(created["@id"], expected_iri);
    assert_eq!(created["author"], author_iri);

    insta::assert_json_snapshot!("bookstore_created_book", created, {
        ".id" => "[uuid-v7]",
        ".author" => "/api/authors/[uuid-v7]",
        ".published_at" => "[timestamp]",
        r#"["@id"]"# => "/api/books/[uuid-v7]",
    });

    // 2. PATCH /api/books/{uuid} updates price and clears nullable summary
    let resp = client
        .patch(format!("{base}/api/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/merge-patch+json")
        .body(r#"{"price": "24.99", "summary": null}"#)
        .send()
        .await
        .expect("patch");
    assert_eq!(resp.status(), StatusCode::OK);
    let patched: Value = resp.json().await.expect("json");
    assert_eq!(patched["price"], "24.99");
    assert_eq!(patched["summary"], Value::Null);
    assert_eq!(patched["title"], "Dune");

    // 3. PUT /api/books/{uuid} replaces all writable fields while preserving id and published_at
    let original_published_at = patched["published_at"].clone();
    let resp = client
        .put(format!("{base}/api/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(
            json!({
                "title": "Dune (Collector Edition)",
                "price": "39.99",
                "summary": "Hardcover edition",
                "published_year": 1965,
                "author": author_iri
            })
            .to_string(),
        )
        .send()
        .await
        .expect("put");
    assert_eq!(resp.status(), StatusCode::OK);
    let replaced: Value = resp.json().await.expect("json");
    assert_eq!(replaced["id"], book_id.to_string());
    assert_eq!(replaced["title"], "Dune (Collector Edition)");
    assert_eq!(replaced["published_at"], original_published_at);

    // 4. DELETE /api/books/{uuid} -> 204, then GET -> 404
    let resp = client
        .delete(format!("{base}/api/books/{book_id}"))
        .send()
        .await
        .expect("delete");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let resp = client
        .get(format!("{base}/api/books/{book_id}"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get deleted");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    server.abort();
}

#[tokio::test]
async fn filters_ordering_subresources_pagination_modes_and_reviews_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    let (herbert_id, herbert_iri) = create_author(&client, &base, "Frank Herbert").await;
    let (_, asimov_iri) = create_author(&client, &base, "Isaac Asimov").await;
    let (_, simmons_iri) = create_author(&client, &base, "Dan Simmons").await;

    for (title, price, summary, year, author) in [
        (
            "Dune",
            "19.99",
            Some("Desert planet epic"),
            1965,
            &herbert_iri,
        ),
        (
            "Foundation",
            "15.50",
            Some("Galactic Empire"),
            1951,
            &asimov_iri,
        ),
        ("Hyperion", "17.25", None, 1989, &simmons_iri),
    ] {
        let resp = post_jsonld(
            &client,
            &format!("{base}/api/books"),
            json!({
                "title": title,
                "price": price,
                "summary": summary,
                "published_year": year,
                "author": author
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // 1. Paginated collection with hydra:search & query-preserving hydra:view
    let collection: Value = client
        .get(format!("{base}/api/books?page=1&itemsPerPage=2"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get collection")
        .json()
        .await
        .expect("json");
    insta::assert_json_snapshot!("bookstore_books_collection_page1", collection, {
        r#"["hydra:member"][].id"# => "[uuid-v7]",
        r#"["hydra:member"][].author"# => "/api/authors/[uuid-v7]",
        r#"["hydra:member"][].published_at"# => "[timestamp]",
        r#"["hydra:member"][]["@id"]"# => "/api/books/[uuid-v7]",
    });

    // 2. Exhaustive filters: related author.name + range + exists + sparse fieldset + order
    let filtered: Value = client
        .get(format!(
            "{base}/api/books?author.name=herbert&price[gte]=15&exists[summary]=true&properties[]=title&properties[]=price"
        ))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("filtered")
        .json()
        .await
        .expect("json");
    assert_eq!(filtered["hydra:totalItems"], 1);
    let member = filtered["hydra:member"][0].as_object().unwrap();
    assert_eq!(member["title"], "Dune");
    assert_eq!(member["price"], "19.99");
    assert!(!member.contains_key("published_year"));

    // 3. Subresource /api/authors/{author_id}/books
    let author_books: Value = client
        .get(format!("{base}/api/authors/{herbert_id}/books"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("subresource")
        .json()
        .await
        .expect("json");
    assert_eq!(
        author_books["@id"],
        format!("/api/authors/{herbert_id}/books")
    );
    assert_eq!(author_books["hydra:totalItems"], 1);
    assert_eq!(author_books["hydra:member"][0]["title"], "Dune");

    // 4. Partial pagination omits hydra:totalItems
    let partial: Value = client
        .get(format!("{base}/api/books?partial=true&itemsPerPage=2"))
        .send()
        .await
        .expect("partial")
        .json()
        .await
        .expect("json");
    assert!(partial.get("hydra:totalItems").is_none());
    assert!(partial["hydra:view"]["hydra:next"].is_string());

    server.abort();
}

#[tokio::test]
async fn reviews_camel_case_embedded_book_and_subresource_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();
    let (_, author_iri) = create_author(&client, &base, "Frank Herbert").await;

    let book_resp = post_jsonld(
        &client,
        &format!("{base}/api/books"),
        json!({
            "title": "Dune",
            "price": "19.99",
            "published_year": 1965,
            "author": author_iri
        }),
    )
    .await;
    assert_eq!(book_resp.status(), StatusCode::CREATED);
    let book: Value = book_resp.json().await.expect("json");
    let dune_id = assert_uuid_v7(book["id"].as_str().unwrap());

    // Reviews use camelCase and embed Book inline on POST & GET item
    let resp = post_jsonld(
        &client,
        &format!("{base}/api/reviews"),
        json!({
            "book": format!("/api/books/{dune_id}"),
            "reviewerName": "Alice",
            "rating": 5,
            "comment": "Masterpiece"
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let review: Value = resp.json().await.expect("json");
    assert_eq!(review["reviewerName"], "Alice");
    assert_eq!(review["book"]["@id"], format!("/api/books/{dune_id}"));
    assert_eq!(review["book"]["title"], "Dune");

    // Verify JSON keys preserve struct declaration order (not alphabetical)
    let review_keys: Vec<&str> = review
        .as_object()
        .expect("review object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        review_keys,
        vec![
            "@context",
            "@id",
            "@type",
            "id",
            "book",
            "reviewerName",
            "rating",
            "comment",
            "createdAt",
        ]
    );

    // Subresource /api/books/{book_id}/reviews
    let book_reviews: Value = client
        .get(format!("{base}/api/books/{dune_id}/reviews"))
        .send()
        .await
        .expect("book reviews")
        .json()
        .await
        .expect("json");
    assert_eq!(book_reviews["hydra:totalItems"], 1);

    server.abort();
}

#[tokio::test]
async fn validation_iri_errors_content_negotiation_and_openapi_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();
    let (_, author_iri) = create_author(&client, &base, "Frank Herbert").await;

    // 1. Foreign IRI in write payload -> 400 Bad Request
    let resp = post_jsonld(
        &client,
        &format!("{base}/api/books"),
        json!({
            "title": "Dune",
            "price": "19.99",
            "published_year": 1965,
            "author": format!("/api/books/{}", Uuid::now_v7())
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // 2. Valid IRI route pointing to non-existent author -> 422 ConstraintViolation from processor
    let resp = post_jsonld(
        &client,
        &format!("{base}/api/books"),
        json!({
            "title": "Dune",
            "price": "19.99",
            "published_year": 1965,
            "author": format!("/api/authors/{}", Uuid::now_v7())
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "ConstraintViolation");
    assert_eq!(body["violations"][0]["propertyPath"], "author");

    // 3. Garde validation failure (empty title + negative price) -> 422 ConstraintViolation
    let resp = post_jsonld(
        &client,
        &format!("{base}/api/books"),
        json!({
            "title": "",
            "price": "-5.00",
            "published_year": 1965,
            "author": author_iri
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = resp.json().await.expect("json");
    assert_eq!(body["@type"], "ConstraintViolation");
    assert!(body["violations"].as_array().unwrap().len() >= 2);

    // 4. Strict Accept / Content-Type negotiation & browser Accept header
    let resp = client
        .get(format!("{base}/api/books"))
        .header(ACCEPT, "application/xml")
        .send()
        .await
        .expect("xml");
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);

    let resp = client
        .get(format!("{base}/api/books"))
        .header(
            ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await
        .expect("browser");
    assert_eq!(resp.status(), StatusCode::OK);

    // 5. OpenAPI 3.1 JSON & Swagger UI
    let spec: Value = client
        .get(format!("{base}/api/docs.json"))
        .send()
        .await
        .expect("openapi")
        .json()
        .await
        .expect("json");
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["paths"]["/api/authors/{author_id}/books"]["get"].is_object());
    assert!(spec["paths"]["/api/books/{id}"]["put"].is_object());
    assert!(spec["paths"]["/api/books/{book_id}/reviews"]["get"].is_object());

    let resp = client
        .get(format!("{base}/api/docs"))
        .send()
        .await
        .expect("docs");
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.text()
            .await
            .unwrap()
            .to_ascii_lowercase()
            .contains("swagger")
    );

    server.abort();
}

async fn get_jsonld(client: &Client, url: &str) -> reqwest::Response {
    client
        .get(url)
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("get jsonld")
}

#[tokio::test]
async fn hydra_entrypoint_contexts_docs_schemas_and_ui_routes_over_real_http() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();
    let expected_link =
        r#"</api/docs.jsonld>; rel="http://www.w3.org/ns/hydra/core#apiDocumentation""#;

    // 1. Hydra Entrypoint at GET /api
    let resp = get_jsonld(&client, &format!("{base}/api")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(LINK).unwrap(), expected_link);
    let entrypoint: Value = resp.json().await.expect("json");
    insta::assert_json_snapshot!("bookstore_entrypoint", entrypoint);

    // 2. External @context documents
    let resp = get_jsonld(&client, &format!("{base}/api/contexts/Book")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(LINK).unwrap(), expected_link);
    let book_ctx: Value = resp.json().await.expect("json");
    insta::assert_json_snapshot!("bookstore_context_book", book_ctx);

    for path in [
        "/api/contexts/Entrypoint",
        "/api/contexts/Author",
        "/api/contexts/Review",
        "/api/contexts/Error",
        "/api/contexts/ConstraintViolation",
    ] {
        let resp = get_jsonld(&client, &format!("{base}{path}")).await;
        assert_eq!(resp.status(), StatusCode::OK, "GET {path}");
        assert_eq!(resp.headers().get(LINK).unwrap(), expected_link);
    }

    // 3. Hydra ApiDocumentation at GET /api/docs.jsonld
    let resp = get_jsonld(&client, &format!("{base}/api/docs.jsonld")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(LINK).unwrap(), expected_link);
    let hydra_docs: Value = resp.json().await.expect("json");
    assert_eq!(hydra_docs["@type"], "hydra:ApiDocumentation");
    assert_eq!(hydra_docs["hydra:title"], "Bookstore API");
    assert_eq!(hydra_docs["hydra:entrypoint"], "/api");
    let class_titles: Vec<&str> = hydra_docs["hydra:supportedClass"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["hydra:title"].as_str())
        .collect();
    for expected in ["Author", "Book", "Review", "Error", "ConstraintViolation"] {
        assert!(class_titles.contains(&expected));
    }

    // 4. Collection endpoint carries Hydra Link header
    let resp = get_jsonld(&client, &format!("{base}/api/books")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(LINK).unwrap(), expected_link);

    // 5. JSON Schema Draft 2020-12 endpoint
    let resp = client
        .get(format!("{base}/api/schemas/Book.json"))
        .send()
        .await
        .expect("book schema");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(CONTENT_TYPE).unwrap(),
        "application/schema+json; charset=utf-8"
    );
    let schema: Value = resp.json().await.expect("json");
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["$id"], "/api/schemas/Book.json");
    assert_eq!(schema["title"], "Book.jsonld");

    // 6. ReDoc & Scalar UIs served alongside Swagger UI
    for (path, needle) in [("/api/redoc", "redoc"), ("/api/scalar", "scalar")] {
        let resp = client
            .get(format!("{base}{path}"))
            .send()
            .await
            .expect(path);
        assert_eq!(resp.status(), StatusCode::OK, "GET {path}");
        assert!(resp.text().await.unwrap().to_lowercase().contains(needle));
    }

    server.abort();
}

#[tokio::test]
async fn landing_page_serves_html_and_links_to_live_api_sections() {
    let (base, server) = spawn_bookstore().await;
    let client = Client::new();

    let landing = client
        .get(format!("{base}/"))
        .header(ACCEPT, "text/html")
        .send()
        .await
        .expect("landing page");
    assert_eq!(landing.status(), StatusCode::OK);
    assert!(
        landing
            .headers()
            .get(CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );

    let html = landing.text().await.expect("html");
    assert!(
        html.contains("bulma@1.0.4/css/bulma.min.css"),
        "landing page should load Bulma from CDN"
    );
    assert!(
        !html.contains("/api/books"),
        "landing page should focus on framework overview and docs rather than bookstore endpoints"
    );

    let linked_docs = [
        "/api",
        "/api/docs",
        "/api/redoc",
        "/api/scalar",
        "/api/docs.json",
        "/api/docs.jsonld",
    ];
    for path in linked_docs {
        assert!(
            html.contains(&format!(r#"href="{path}""#)),
            "landing page missing documentation link `{path}`"
        );
        let resp = client
            .get(format!("{base}{path}"))
            .header(
                ACCEPT,
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .send()
            .await
            .expect("follow link");
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "linked documentation endpoint `{path}` must respond 200 OK"
        );
    }

    server.abort();
}

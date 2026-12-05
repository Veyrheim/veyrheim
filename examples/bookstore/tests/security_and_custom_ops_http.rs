//! Real HTTP integration tests for Bookstore security and custom operations across SQLite
//! (file-backed), PostgreSQL, and MySQL: HS256 JWT authentication, admin-protected custom typed
//! DTO operation (`POST /books/{id}/discount`), non-SQL `FeaturedQuote` with property-level
//! security, and the `BookStatus` enum resource.

mod common;

use bookstore::auth::{DEFAULT_JWT_SECRET, issue_token};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, StatusCode};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};

macro_rules! backend_tests {
    ($sqlite:ident, $postgres:ident, $mysql:ident, $runner:ident) => {
        #[tokio::test]
        async fn $sqlite() {
            common::with_isolated_database(common::TestBackend::Sqlite, $runner).await;
        }

        #[tokio::test]
        #[ignore = "requires TEST_POSTGRES_URL"]
        async fn $postgres() {
            common::with_isolated_database(common::TestBackend::Postgres, $runner).await;
        }

        #[tokio::test]
        #[ignore = "requires TEST_MYSQL_URL"]
        async fn $mysql() {
            common::with_isolated_database(common::TestBackend::Mysql, $runner).await;
        }
    };
}

async fn spawn_seeded_bookstore(db: &DatabaseConnection) -> (String, common::ServerGuard) {
    bookstore::seed_sample_data(db)
        .await
        .expect("seed sample data");
    let router = bookstore::build_app(db)
        .expect("build bookstore app")
        .into_router();
    common::spawn_router(router).await
}

async fn run_jwt_auth_and_custom_discount_operation(db: DatabaseConnection) {
    let (base, _server) = spawn_seeded_bookstore(&db).await;
    let client = Client::new();

    let user_jwt =
        issue_token(DEFAULT_JWT_SECRET, "reader-1", vec!["ROLE_USER".into()]).expect("user jwt");
    let admin_jwt = issue_token(
        DEFAULT_JWT_SECRET,
        "admin-1",
        vec!["ROLE_ADMIN".into(), "ROLE_USER".into()],
    )
    .expect("admin jwt");

    let books: Value = client
        .get(format!("{base}/api/books?title=Dune"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("books")
        .json()
        .await
        .expect("json");
    let dune_id = books["hydra:member"][0]["id"].as_str().expect("dune id");
    let discount_url = format!("{base}/api/books/{dune_id}/discount");

    let resp = client
        .post(&discount_url)
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .body(json!({ "percent": 20 }).to_string())
        .send()
        .await
        .expect("anon discount");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = client
        .post(&discount_url)
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .header(AUTHORIZATION, "Bearer not.a.real.jwt")
        .body(json!({ "percent": 20 }).to_string())
        .send()
        .await
        .expect("invalid jwt");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = client
        .post(&discount_url)
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .header(AUTHORIZATION, format!("Bearer {user_jwt}"))
        .body(json!({ "percent": 20 }).to_string())
        .send()
        .await
        .expect("user discount");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let err: Value = resp.json().await.expect("json");
    assert_eq!(
        err["detail"],
        "Administrator role required to apply catalog discounts."
    );

    let resp = client
        .post(&discount_url)
        .header(ACCEPT, "application/ld+json")
        .header(CONTENT_TYPE, "application/ld+json")
        .header(AUTHORIZATION, format!("Bearer {admin_jwt}"))
        .body(json!({ "percent": 20 }).to_string())
        .send()
        .await
        .expect("admin discount");
    assert_eq!(resp.status(), StatusCode::OK);
    let discount: Value = resp.json().await.expect("json");
    assert_eq!(discount["@context"], "/api/contexts/Book");
    assert_eq!(discount["original_price"], "19.99");
    assert_eq!(discount["discounted_price"], "15.99");
    assert_eq!(discount["percent"], 20);
}

backend_tests!(
    jwt_auth_and_custom_discount_operation_over_real_http,
    jwt_auth_and_custom_discount_operation_over_real_http_postgres,
    jwt_auth_and_custom_discount_operation_over_real_http_mysql,
    run_jwt_auth_and_custom_discount_operation
);

async fn run_non_sql_quotes_property_security_and_enum_statuses(db: DatabaseConnection) {
    let (base, _server) = spawn_seeded_bookstore(&db).await;
    let client = Client::new();
    let admin_jwt = issue_token(
        DEFAULT_JWT_SECRET,
        "admin-1",
        vec!["ROLE_ADMIN".into(), "ROLE_USER".into()],
    )
    .expect("admin jwt");

    let anon_quote: Value = client
        .get(format!("{base}/api/quotes/fear"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("anon quote")
        .json()
        .await
        .expect("json");
    assert_eq!(anon_quote["@type"], "https://schema.org/Quotation");
    assert!(anon_quote.get("curated_by").is_none());

    let admin_quote: Value = client
        .get(format!("{base}/api/quotes/fear"))
        .header(ACCEPT, "application/ld+json")
        .header(AUTHORIZATION, format!("Bearer {admin_jwt}"))
        .send()
        .await
        .expect("admin quote")
        .json()
        .await
        .expect("json");
    assert_eq!(admin_quote["curated_by"], "editor-alice");

    let statuses: Value = client
        .get(format!("{base}/api/book-statuses"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("statuses")
        .json()
        .await
        .expect("json");
    assert_eq!(statuses["hydra:totalItems"], 3);
    assert_eq!(
        statuses["hydra:member"][2]["@id"],
        "/api/book-statuses/out_of_print"
    );

    let status_item: Value = client
        .get(format!("{base}/api/book-statuses/out_of_print"))
        .header(ACCEPT, "application/ld+json")
        .send()
        .await
        .expect("status item")
        .json()
        .await
        .expect("json");
    assert_eq!(status_item["label"], "OutOfPrint");

    let spec: Value = client
        .get(format!("{base}/api/docs.json"))
        .send()
        .await
        .expect("openapi")
        .json()
        .await
        .expect("json");
    assert!(spec["components"]["securitySchemes"]["bearerAuth"].is_object());
    assert!(spec["paths"]["/api/books/{id}/discount"]["post"]["responses"]["401"].is_object());
    assert!(spec["paths"]["/api/books/{id}/discount"]["post"]["responses"]["403"].is_object());
    assert!(spec["paths"]["/api/book-statuses"]["get"].is_object());
    assert!(spec["paths"]["/api/quotes"]["get"].is_object());
}

backend_tests!(
    non_sql_quotes_property_security_and_enum_statuses_over_real_http,
    non_sql_quotes_property_security_and_enum_statuses_over_real_http_postgres,
    non_sql_quotes_property_security_and_enum_statuses_over_real_http_mysql,
    run_non_sql_quotes_property_security_and_enum_statuses
);

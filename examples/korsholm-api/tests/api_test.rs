//! End-to-end integration test suite for the **Korsholm Atelier** e-commerce clothing API.
//!
//! Every test runs against a fresh file-backed SQLite database initialized using the real SQL
//! migration in `migrations/` and seeded using the real SQL seed script in `seeds/`.

use std::path::PathBuf;

use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use uuid::Uuid;
use veyrheim::BuiltApp;
use veyrheim::test::TestClient;

use korsholm_api::jwt_authenticator::JwtConfig;
use korsholm_api::product::Product;

const ADMIN_EMAIL: &str = "admin@korsholm.studio";
const ADMIN_PASS: &str = "KorsholmAdmin2026!";
const CUSTOMER_EMAIL: &str = "claire.lindqvist@example.com";
const CUSTOMER_PASS: &str = "KorsholmCustomer2026!";

const CAT_OUTERWEAR_ID: &str = "019501a0-0000-7000-8000-000000000101";
const COL_AW26_ID: &str = "019501a0-0000-7000-8000-000000000201";
const PROD_COAT_ID: &str = "019501a0-0000-7000-8000-000000000301";
const VAR_COAT_M_ID: &str = "019501a0-0000-7000-8000-000000000402";
const VAR_SCARF_OS_ID: &str = "019501a0-0000-7000-8000-000000000419";
const ADDR_CLAIRE_HOME_ID: &str = "019501a0-0000-7000-8000-000000000501";
const REVIEW_CLAIRE_ID: &str = "019501a0-0000-7000-8000-000000000701";

struct TempDbGuard(PathBuf);

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

async fn apply_sql_up(db: &DatabaseConnection, sql: &str) {
    let up_only = sql.split("-- migrate:down").next().unwrap_or(sql);
    db.execute_unprepared(up_only)
        .await
        .unwrap_or_else(|err| panic!("SQL script failed: {err}"));
}

async fn boot_seeded_env() -> (TempDbGuard, BuiltApp) {
    let db_path = std::env::temp_dir().join(format!("korsholm_test_{}.sqlite", Uuid::now_v7()));
    let url = format!("sqlite://{}?mode=rwc", db_path.display());
    let db = korsholm_api::init_db(&url).await.expect("init sqlite");

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut migs: Vec<PathBuf> = std::fs::read_dir(manifest_dir.join("migrations"))
        .expect("read migrations")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("sql"))
        .collect();
    migs.sort();
    for file in migs {
        let sql = std::fs::read_to_string(&file).expect("read migration");
        apply_sql_up(&db, &sql).await;
    }

    let mut seeds: Vec<PathBuf> = std::fs::read_dir(manifest_dir.join("seeds"))
        .expect("read seeds")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("sql"))
        .collect();
    seeds.sort();
    for file in seeds {
        let sql = std::fs::read_to_string(&file).expect("read seed");
        apply_sql_up(&db, &sql).await;
    }

    let app = korsholm_api::build_app_with_jwt(db, &JwtConfig::new("korsholm-test-secret"))
        .expect("build korsholm app");
    (TempDbGuard(db_path), app)
}

async fn login_token(client: &TestClient, email: &str, password: &str) -> String {
    let resp = client
        .post(
            "/api/auth/login",
            &json!({ "email": email, "password": password }),
        )
        .await;
    resp.assert_ok().assert_jsonld_content_type();
    resp.json()["access_token"]
        .as_str()
        .expect("access_token")
        .to_owned()
}

#[tokio::test]
async fn auth_registration_login_profile_and_security_boundaries() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);

    anon.get("/api/auth/me").await.assert_hydra_error(401);
    anon.clone()
        .with_bearer_token("not-a-valid-jwt")
        .get("/api/auth/me")
        .await
        .assert_hydra_error(401);

    anon.post(
        "/api/auth/login",
        &json!({ "email": CUSTOMER_EMAIL, "password": "wrong-password" }),
    )
    .await
    .assert_hydra_error(401);

    let customer_jwt = login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await;
    let customer = anon.clone().with_bearer_token(customer_jwt);
    let me = customer.get("/api/auth/me").await;
    me.assert_ok()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({
            "email": CUSTOMER_EMAIL,
            "full_name": "Claire Lindqvist",
            "role": "ROLE_CUSTOMER",
        }));
    assert!(me.json().get("password_hash").is_none());

    customer.get("/api/users").await.assert_hydra_error(403);
    customer
        .post(
            "/api/categories",
            &json!({ "name": "Hats", "slug": "hats", "sort_order": 9 }),
        )
        .await
        .assert_hydra_error(403);
    customer
        .get("/api/promo-codes")
        .await
        .assert_hydra_error(403);

    let invalid = anon
        .post(
            "/api/auth/register",
            &json!({ "email": "invalid-email", "password": "short", "full_name": "" }),
        )
        .await;
    invalid
        .assert_constraint_violation("email")
        .assert_constraint_violation("password")
        .assert_constraint_violation("full_name");

    let reg = anon
        .post(
            "/api/auth/register",
            &json!({
                "email": "Mads.Berg@Example.com",
                "password": "NordicTailoring2026!",
                "full_name": "Mads Berg"
            }),
        )
        .await;
    reg.assert_created().assert_json_contains(&json!({
        "email": "mads.berg@example.com",
        "token_type": "Bearer",
        "roles": ["ROLE_CUSTOMER"]
    }));

    anon.post(
        "/api/auth/register",
        &json!({
            "email": "mads.berg@example.com",
            "password": "AnotherPassword2026!",
            "full_name": "Duplicate"
        }),
    )
    .await
    .assert_hydra_error(409);

    let admin_jwt = login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await;
    let admin = anon.clone().with_bearer_token(admin_jwt);
    admin
        .get("/api/users")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(3), 3);
}

#[tokio::test]
async fn catalog_browsing_filtering_subresources_enums_and_http_caching() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);

    anon.get("/api/categories")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(5), 5);
    anon.get("/api/collections")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(3), 3);
    anon.get("/api/order-statuses")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(6), 6);
    anon.get("/api/clothing-sizes")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(6), 6);

    let products_resp = anon
        .get("/api/products?category.name=Outerwear&base_price[gte]=380&order[base_price]=desc")
        .await;
    products_resp
        .assert_ok()
        .assert_matches_collection_schema::<Product>()
        .assert_hydra_collection(Some(2), 2);
    assert_eq!(
        products_resp.json()["hydra:member"][0]["slug"],
        "skagen-boiled-wool-overcoat"
    );

    let etag = products_resp
        .header("etag")
        .expect("public catalog must emit strong ETag")
        .to_owned();
    assert!(
        products_resp
            .header("cache-control")
            .unwrap_or_default()
            .contains("public")
    );
    anon.get_with_headers(
        "/api/products?category.name=Outerwear&base_price[gte]=380&order[base_price]=desc",
        &[("if-none-match", etag.as_str())],
    )
    .await
    .assert_not_modified();

    let sparse = anon
        .get(&format!(
            "/api/products/{PROD_COAT_ID}?properties[]=name&properties[]=base_price"
        ))
        .await;
    sparse.assert_ok();
    let sparse_json = sparse.json();
    let sparse_obj = sparse_json.as_object().unwrap();
    assert!(sparse_obj.contains_key("name"));
    assert!(sparse_obj.contains_key("base_price"));
    assert!(!sparse_obj.contains_key("description"));

    anon.get(&format!("/api/categories/{CAT_OUTERWEAR_ID}/products"))
        .await
        .assert_ok()
        .assert_hydra_collection(Some(2), 2);
    anon.get(&format!("/api/collections/{COL_AW26_ID}/products"))
        .await
        .assert_ok()
        .assert_hydra_collection(Some(5), 5);
    anon.get(&format!("/api/products/{PROD_COAT_ID}/variants"))
        .await
        .assert_ok()
        .assert_hydra_collection(Some(4), 4);

    let admin_jwt = login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await;
    let admin = anon.clone().with_bearer_token(admin_jwt);

    let restocked = admin
        .post(
            &format!("/api/variants/{VAR_COAT_M_ID}/adjust-stock"),
            &json!({ "delta": 6, "reason": "Atelier restock" }),
        )
        .await;
    restocked
        .assert_ok()
        .assert_json_contains(&json!({ "stock_quantity": 20 }));

    admin
        .post(
            &format!("/api/variants/{VAR_COAT_M_ID}/adjust-stock"),
            &json!({ "delta": -999 }),
        )
        .await
        .assert_constraint_violation("delta");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn shopping_cart_promo_validation_transactional_checkout_and_cancellation() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let customer_jwt = login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await;
    let customer = anon.clone().with_bearer_token(customer_jwt);

    let initial_cart = customer.get("/api/cart").await;
    initial_cart.assert_ok().assert_json_contains(&json!({
        "currency": "EUR",
        "item_count": 0,
        "subtotal": "0.00",
        "total_amount": "0.00"
    }));
    let cart_id = initial_cart.json()["cart_id"].as_str().unwrap().to_owned();

    let added = customer
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{VAR_COAT_M_ID}"),
                "quantity": 1
            }),
        )
        .await;
    added
        .assert_created()
        .assert_json_contains(&json!({ "quantity": 1 }));

    let merged = customer
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{VAR_COAT_M_ID}"),
                "quantity": 1
            }),
        )
        .await;
    merged
        .assert_created()
        .assert_json_contains(&json!({ "quantity": 2 }));

    customer
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{VAR_COAT_M_ID}"),
                "quantity": 40
            }),
        )
        .await
        .assert_constraint_violation("quantity");

    anon.post(
        "/api/promo-codes/validate",
        &json!({ "code": "welcome15", "subtotal": "840.00" }),
    )
    .await
    .assert_ok()
    .assert_json_contains(&json!({
        "code": "WELCOME15",
        "valid": true,
        "discount_amount": "126.00"
    }));

    anon.post(
        "/api/promo-codes/validate",
        &json!({ "code": "ARCHIVE10", "subtotal": "840.00" }),
    )
    .await
    .assert_ok()
    .assert_json_contains(&json!({ "valid": false, "discount_amount": "0.00" }));

    customer
        .patch(
            &format!("/api/carts/{cart_id}"),
            &json!({ "promo_code": "WELCOME15" }),
        )
        .await
        .assert_ok();

    customer
        .get("/api/cart")
        .await
        .assert_ok()
        .assert_json_contains(&json!({
            "item_count": 2,
            "subtotal": "840.00",
            "discount_amount": "126.00",
            "shipping_amount": "0.00",
            "tax_amount": "142.80",
            "total_amount": "856.80"
        }));

    let order = customer
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({
                "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}")
            }),
        )
        .await;
    order
        .assert_created()
        .assert_jsonld_content_type()
        .assert_json_contains(&json!({
            "status": "pending",
            "subtotal": "840.00",
            "discount_amount": "126.00",
            "shipping_amount": "0.00",
            "tax_amount": "142.80",
            "total_amount": "856.80",
            "promo_code": "WELCOME15"
        }));
    assert!(
        order.json()["order_number"]
            .as_str()
            .unwrap()
            .starts_with("KH-2026-")
    );
    assert!(order.json().get("internal_notes").is_none());
    let order_id = order.json()["id"].as_str().unwrap().to_owned();

    anon.get(&format!("/api/variants/{VAR_COAT_M_ID}"))
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "stock_quantity": 12 }));

    customer
        .get(&format!("/api/orders/{order_id}/items"))
        .await
        .assert_ok()
        .assert_hydra_collection(Some(1), 1)
        .assert_json_contains(&json!({
            "hydra:member": [{
                "sku": "KH-COAT-OBS-M",
                "quantity": 2,
                "unit_price": "420.00",
                "line_total": "840.00"
            }]
        }));

    customer
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({
                "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}")
            }),
        )
        .await
        .assert_hydra_error(409);

    customer
        .post(
            &format!("/api/orders/{order_id}/cancel"),
            &json!({ "reason": "Switching to size L" }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "status": "cancelled" }));

    anon.get(&format!("/api/variants/{VAR_COAT_M_ID}"))
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "stock_quantity": 14 }));

    customer
        .post(&format!("/api/orders/{order_id}/cancel"), &json!({}))
        .await
        .assert_hydra_error(409);
}

#[tokio::test]
async fn order_fulfillment_state_machine_and_admin_property_redaction() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let customer = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);
    let admin = anon
        .clone()
        .with_bearer_token(login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await);

    let cart_id = customer.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    customer
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"), "quantity": 1 }),
        )
        .await
        .assert_created();
    let order = customer
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await;
    order.assert_created().assert_json_contains(&json!({
        "subtotal": "135.00",
        "shipping_amount": "12.00",
        "tax_amount": "27.00",
        "total_amount": "174.00"
    }));
    let order_id = order.json()["id"].as_str().unwrap().to_owned();

    admin
        .patch(
            &format!("/api/orders/{order_id}"),
            &json!({ "internal_notes": "Include handwritten atelier care card" }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({
            "internal_notes": "Include handwritten atelier care card"
        }));

    let cust_order = customer.get(&format!("/api/orders/{order_id}")).await;
    cust_order.assert_ok();
    assert!(cust_order.json().get("internal_notes").is_none());

    admin
        .post(
            &format!("/api/orders/{order_id}/status"),
            &json!({ "status": "shipped" }),
        )
        .await
        .assert_constraint_violation("status");

    for (next_status, tracking) in [
        ("paid", None),
        ("packed", None),
        ("shipped", Some("DHL-DK-778899")),
        ("delivered", None),
    ] {
        let mut payload = json!({ "status": next_status });
        if let Some(code) = tracking {
            payload["tracking_number"] = json!(code);
        }
        admin
            .post(&format!("/api/orders/{order_id}/status"), &payload)
            .await
            .assert_ok()
            .assert_json_contains(&json!({ "status": next_status }));
    }

    customer
        .post(&format!("/api/orders/{order_id}/cancel"), &json!({}))
        .await
        .assert_hydra_error(409);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn cross_customer_ownership_isolation_and_verified_reviews() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let claire = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);

    let cart_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    claire
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_COAT_M_ID}"), "quantity": 1 }),
        )
        .await
        .assert_created();
    let claire_order = claire
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await;
    claire_order.assert_created();
    let claire_order_id = claire_order.json()["id"].as_str().unwrap().to_owned();

    let soren_reg = anon
        .post(
            "/api/auth/register",
            &json!({
                "email": "soren.isolation@example.com",
                "password": "SorenPassword2026!",
                "full_name": "Soren Isolation"
            }),
        )
        .await;
    soren_reg.assert_created();
    let soren = anon.clone().with_bearer_token(
        soren_reg.json()["access_token"]
            .as_str()
            .unwrap()
            .to_owned(),
    );

    soren
        .get("/api/addresses")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(0), 0);
    soren
        .get("/api/orders")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(0), 0);
    soren
        .get("/api/order-items")
        .await
        .assert_ok()
        .assert_hydra_collection(Some(0), 0);

    soren
        .get(&format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}"))
        .await
        .assert_hydra_error(403);
    soren
        .get(&format!("/api/orders/{claire_order_id}"))
        .await
        .assert_hydra_error(403);
    soren
        .get(&format!("/api/orders/{claire_order_id}/items"))
        .await
        .assert_hydra_error(403);
    soren
        .patch(
            &format!("/api/reviews/{REVIEW_CLAIRE_ID}"),
            &json!({ "title": "Hijacked" }),
        )
        .await
        .assert_hydra_error(403);

    let soren_review = soren
        .post(
            "/api/reviews",
            &json!({
                "product": format!("/api/products/{PROD_COAT_ID}"),
                "rating": 4,
                "fit_feedback": "true_to_size",
                "title": "Tried on in showroom"
            }),
        )
        .await;
    soren_review.assert_created().assert_json_contains(&json!({
        "author_name": "Soren Isolation",
        "verified_purchase": false
    }));

    let claire_review = claire
        .post(
            "/api/reviews",
            &json!({
                "product": format!("/api/products/{PROD_COAT_ID}"),
                "rating": 5,
                "fit_feedback": "true_to_size",
                "title": "Second winter wearing it"
            }),
        )
        .await;
    claire_review.assert_created().assert_json_contains(&json!({
        "author_name": "Claire Lindqvist",
        "verified_purchase": true
    }));
}

#[tokio::test]
async fn customized_openapi_docs_uis_hydra_and_health_over_real_tcp_http() {
    let (_guard, app) = boot_seeded_env().await;
    let router = korsholm_api::into_http_router(app);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tcp");
    let addr = listener.local_addr().expect("local addr");
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("reqwest client");
    let base = format!("http://{addr}");

    let health: Value = http
        .get(format!("{base}/health"))
        .send()
        .await
        .expect("health")
        .json()
        .await
        .expect("health json");
    assert_eq!(health["status"], "ok");
    assert_eq!(health["service"], "korsholm-api");

    let root = http.get(format!("{base}/")).send().await.expect("root");
    assert_eq!(root.status(), 307);
    assert_eq!(root.headers().get("location").unwrap(), "/api/scalar");

    let spec: Value = http
        .get(format!("{base}/api/docs.json"))
        .send()
        .await
        .expect("openapi")
        .json()
        .await
        .expect("openapi json");
    assert_eq!(spec["openapi"], "3.1.0");
    assert_eq!(spec["info"]["title"], "Korsholm Atelier Commerce API");
    assert_eq!(spec["info"]["contact"]["email"], "api@korsholm.studio");
    let spec_str = spec.to_string();
    assert!(!spec_str.contains(ADMIN_PASS));
    assert!(!spec_str.contains(CUSTOMER_PASS));
    assert_eq!(spec["servers"].as_array().unwrap().len(), 3);
    assert!(spec["x-tagGroups"].is_array());
    assert!(spec["paths"]["/health"]["get"].is_object());
    assert!(
        spec["paths"]["/api/auth/login"]["post"]
            .get("security")
            .is_none()
    );
    assert_eq!(
        spec["paths"]["/api/auth/login"]["post"]["requestBody"]["content"]["application/ld+json"]["schema"]
            ["$ref"],
        "#/components/schemas/LoginInput"
    );
    assert_eq!(
        spec["paths"]["/api/carts/{id}/checkout"]["post"]["security"][0]["bearerAuth"],
        json!([])
    );
    assert_eq!(
        spec["paths"]["/api/carts/{id}/checkout"]["post"]["responses"]["201"]["content"]["application/ld+json"]
            ["schema"]["$ref"],
        "#/components/schemas/Order.jsonld"
    );

    for (name, schema) in spec["components"]["schemas"].as_object().unwrap() {
        let is_empty_obj = schema.get("type").and_then(Value::as_str) == Some("object")
            && schema.get("properties").is_none();
        assert!(
            !is_empty_obj,
            "empty component schema `{name}` found in OpenAPI"
        );
    }

    for (path, expected_substr) in [
        ("/api/scalar", "Korsholm Atelier Commerce API"),
        ("/api/redoc", "Korsholm Atelier Commerce API"),
        ("/api/docs/", "swagger"),
        ("/api/docs.jsonld", "hydra:ApiDocumentation"),
        (
            "/api/schemas/Product.json",
            "https://json-schema.org/draft/2020-12/schema",
        ),
    ] {
        let resp = http
            .get(format!("{base}{path}"))
            .header("accept", "*/*")
            .send()
            .await
            .unwrap_or_else(|e| panic!("GET {path} failed: {e}"));
        assert_eq!(resp.status(), 200, "GET {path} status");
        let body = resp.text().await.expect("body text");
        assert!(
            body.to_ascii_lowercase()
                .contains(&expected_substr.to_ascii_lowercase()),
            "GET {path} missing `{expected_substr}`"
        );
    }

    server.abort();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn security_idor_cache_invalidation_and_edge_cases() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let claire = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);
    let admin = anon
        .clone()
        .with_bearer_token(login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await);

    let soren_reg = anon
        .post(
            "/api/auth/register",
            &json!({
                "email": "soren.idor@example.com",
                "password": "SorenPassword2026!",
                "full_name": "Soren Idor"
            }),
        )
        .await;
    soren_reg.assert_created();
    let soren = anon.clone().with_bearer_token(
        soren_reg.json()["access_token"]
            .as_str()
            .unwrap()
            .to_owned(),
    );

    let before = anon.get(&format!("/api/products/{PROD_COAT_ID}")).await;
    before
        .assert_ok()
        .assert_json_contains(&json!({ "base_price": "420.00" }));
    let etag_before = before.assert_etag().to_owned();

    admin
        .patch(
            &format!("/api/products/{PROD_COAT_ID}"),
            &json!({ "base_price": "435.00" }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "base_price": "435.00" }));

    let after = anon
        .get_with_headers(
            &format!("/api/products/{PROD_COAT_ID}"),
            &[("if-none-match", etag_before.as_str())],
        )
        .await;
    after
        .assert_ok()
        .assert_json_contains(&json!({ "base_price": "435.00" }));
    assert_ne!(after.assert_etag(), etag_before);

    let claire_cart_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let added = claire
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"), "quantity": 1 }),
        )
        .await;
    added.assert_created();
    let item_id = added.json()["id"].as_str().unwrap().to_owned();

    soren
        .get(&format!("/api/cart-items/{item_id}"))
        .await
        .assert_hydra_error(403);
    soren
        .get(&format!("/api/carts/{claire_cart_id}/items"))
        .await
        .assert_hydra_error(403);
    soren
        .patch(
            &format!("/api/cart-items/{item_id}"),
            &json!({ "quantity": 2 }),
        )
        .await
        .assert_hydra_error(403);
    soren
        .delete(&format!("/api/cart-items/{item_id}"))
        .await
        .assert_hydra_error(403);

    claire
        .patch(
            &format!("/api/cart-items/{item_id}"),
            &json!({ "quantity": 3 }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "quantity": 3 }));
    claire
        .get("/api/cart")
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "item_count": 3, "subtotal": "405.00" }));

    claire
        .delete(&format!("/api/cart-items/{item_id}"))
        .await
        .assert_no_content();
    claire
        .get("/api/cart")
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "item_count": 0, "subtotal": "0.00" }));

    claire
        .post(
            &format!("/api/carts/{claire_cart_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await
        .assert_constraint_violation("cart");

    let soren_cart_id = soren.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    soren
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"), "quantity": 1 }),
        )
        .await
        .assert_created();
    soren
        .post(
            &format!("/api/carts/{soren_cart_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await
        .assert_hydra_error(403);

    anon.get(&format!("/api/products/{}", Uuid::now_v7()))
        .await
        .assert_hydra_error(404);

    let promo = admin
        .post(
            "/api/promo-codes",
            &json!({
                "code": "ATELIER20",
                "description": "20% VIP preview",
                "discount_type": "percentage",
                "discount_value": "20.00",
                "min_order_amount": "100.00",
                "max_uses": 50,
                "is_active": true
            }),
        )
        .await;
    promo
        .assert_created()
        .assert_json_contains(&json!({ "code": "ATELIER20", "used_count": 0 }));
    let promo_id = promo.json()["id"].as_str().unwrap().to_owned();
    admin
        .delete(&format!("/api/promo-codes/{promo_id}"))
        .await
        .assert_no_content();
}

#[tokio::test]
async fn back_to_back_checkouts_unique_order_numbers_promo_cap_and_currency_lock() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let claire = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);
    let admin = anon
        .clone()
        .with_bearer_token(login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await);

    admin
        .post(
            "/api/promo-codes",
            &json!({
                "code": "ONCE25",
                "description": "Single-use 25 EUR gift",
                "discount_type": "fixed",
                "discount_value": "25.00",
                "min_order_amount": "50.00",
                "max_uses": 1,
                "is_active": true
            }),
        )
        .await
        .assert_created();

    let cart1_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    claire
        .patch(
            &format!("/api/carts/{cart1_id}"),
            &json!({ "currency": "JPY", "promo_code": "ONCE25" }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "currency": "EUR", "promo_code": "ONCE25" }));

    claire
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"), "quantity": 1 }),
        )
        .await
        .assert_created();
    let order1 = claire
        .post(
            &format!("/api/carts/{cart1_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await;
    order1
        .assert_created()
        .assert_json_contains(&json!({ "currency": "EUR", "discount_amount": "25.00" }));
    let order1_num = order1.json()["order_number"].as_str().unwrap().to_owned();

    let cart2_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(cart1_id, cart2_id);
    claire
        .post(
            "/api/cart-items",
            &json!({ "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"), "quantity": 1 }),
        )
        .await
        .assert_created();
    claire
        .post(
            &format!("/api/carts/{cart2_id}/checkout"),
            &json!({
                "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}"),
                "promo_code": "ONCE25"
            }),
        )
        .await
        .assert_constraint_violation("promo_code");

    let order2 = claire
        .post(
            &format!("/api/carts/{cart2_id}/checkout"),
            &json!({ "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}") }),
        )
        .await;
    order2.assert_created();
    let order2_num = order2.json()["order_number"].as_str().unwrap().to_owned();
    assert_ne!(order1_num, order2_num);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn address_crud_default_toggle_ownership_and_order_item_access() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let claire = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);

    let other_reg = anon
        .post(
            "/api/auth/register",
            &json!({
                "email": "mads.addr@example.com",
                "password": "MadsPassword2026!",
                "full_name": "Mads Nielsen"
            }),
        )
        .await;
    other_reg.assert_created();
    let other_jwt = other_reg.json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = anon.clone().with_bearer_token(other_jwt);

    let created = claire
        .post(
            "/api/addresses",
            &json!({
                "label": "Studio",
                "recipient_name": "Claire Lindqvist",
                "line1": "Bredgade 45",
                "city": "Copenhagen",
                "postal_code": "1260",
                "country_code": "DK",
                "is_default": true
            }),
        )
        .await;
    created
        .assert_created()
        .assert_json_contains(&json!({ "label": "Studio", "is_default": true }));
    let addr_id = created.json()["id"].as_str().unwrap().to_owned();

    let list = claire.get("/api/addresses").await;
    list.assert_ok();
    assert!(list.json()["hydra:totalItems"].as_u64().unwrap() >= 2);

    claire
        .get(&format!("/api/addresses/{addr_id}"))
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "city": "Copenhagen" }));

    other
        .get(&format!("/api/addresses/{addr_id}"))
        .await
        .assert_hydra_error(403);
    other
        .patch(
            &format!("/api/addresses/{addr_id}"),
            &json!({ "city": "Malmo" }),
        )
        .await
        .assert_hydra_error(403);
    other
        .delete(&format!("/api/addresses/{addr_id}"))
        .await
        .assert_hydra_error(403);

    claire
        .patch(
            &format!("/api/addresses/{addr_id}"),
            &json!({ "label": "Atelier HQ", "is_default": true }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "label": "Atelier HQ", "is_default": true }));

    claire
        .delete(&format!("/api/addresses/{addr_id}"))
        .await
        .assert_no_content();
    claire
        .get(&format!("/api/addresses/{addr_id}"))
        .await
        .assert_hydra_error(404);

    let cart_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();
    claire
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{VAR_SCARF_OS_ID}"),
                "quantity": 1
            }),
        )
        .await
        .assert_created();
    let order = claire
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({
                "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}")
            }),
        )
        .await;
    order.assert_created();
    let order_id = order.json()["id"].as_str().unwrap().to_owned();

    let items = claire.get(&format!("/api/orders/{order_id}/items")).await;
    items.assert_ok();
    let item_id = items.json()["hydra:member"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    claire
        .get(&format!("/api/order-items/{item_id}"))
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "quantity": 1 }));
    other
        .get(&format!("/api/order-items/{item_id}"))
        .await
        .assert_hydra_error(403);
    claire
        .get(&format!("/api/order-items/{}", Uuid::now_v7()))
        .await
        .assert_hydra_error(404);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn catalog_admin_crud_and_handler_error_paths() {
    let (_guard, app) = boot_seeded_env().await;
    let anon = TestClient::from_app(app);
    let claire = anon
        .clone()
        .with_bearer_token(login_token(&anon, CUSTOMER_EMAIL, CUSTOMER_PASS).await);
    let admin = anon
        .clone()
        .with_bearer_token(login_token(&anon, ADMIN_EMAIL, ADMIN_PASS).await);

    anon.post(
        "/api/auth/register",
        &json!({
            "email": CUSTOMER_EMAIL,
            "password": "AnotherPassword2026!",
            "full_name": "Dup User"
        }),
    )
    .await
    .assert_hydra_error(409);

    let cat = admin
        .post(
            "/api/categories",
            &json!({ "name": "Leather Goods", "slug": "leather-goods", "sort_order": 99 }),
        )
        .await;
    cat.assert_created();
    let category_id = cat.json()["id"].as_str().unwrap().to_owned();
    admin
        .patch(
            &format!("/api/categories/{category_id}"),
            &json!({ "name": "Small Leather Goods" }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "name": "Small Leather Goods" }));

    let col = admin
        .post(
            "/api/collections",
            &json!({
                "name": "Resort 2027",
                "slug": "resort-2027",
                "season": "SS27",
                "is_active": true
            }),
        )
        .await;
    col.assert_created();
    let col_id = col.json()["id"].as_str().unwrap().to_owned();
    admin
        .patch(
            &format!("/api/collections/{col_id}"),
            &json!({ "name": "Resort 2027 Capsule" }),
        )
        .await
        .assert_ok();

    let prod = admin
        .post(
            "/api/products",
            &json!({
                "name": "Cardholder",
                "slug": "calfskin-cardholder",
                "description": "Vegetable-tanned calfskin cardholder.",
                "base_price": "95.00",
                "currency": "EUR",
                "composition": "100% Calfskin",
                "fit": "regular",
                "gender": "unisex",
                "is_featured": false,
                "is_active": true,
                "category": format!("/api/categories/{category_id}"),
                "collection": format!("/api/collections/{col_id}")
            }),
        )
        .await;
    prod.assert_created();
    let prod_id = prod.json()["id"].as_str().unwrap().to_owned();
    admin
        .patch(
            &format!("/api/products/{prod_id}"),
            &json!({ "name": "Calfskin Cardholder" }),
        )
        .await
        .assert_ok();

    let var = admin
        .post(
            "/api/variants",
            &json!({
                "product": format!("/api/products/{prod_id}"),
                "sku": "KH-CH-BLK-OS",
                "size": "OS",
                "color": "Black",
                "color_hex": "#111111",
                "price": "95.00",
                "stock_quantity": 2,
                "is_active": true
            }),
        )
        .await;
    var.assert_created();
    let var_id = var.json()["id"].as_str().unwrap().to_owned();
    admin
        .patch(
            &format!("/api/variants/{var_id}"),
            &json!({ "stock_quantity": 1 }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "stock_quantity": 1 }));

    let promo = admin
        .post(
            "/api/promo-codes",
            &json!({
                "code": "CAP10",
                "description": "10 EUR off",
                "discount_type": "fixed",
                "discount_value": "10.00",
                "min_order_amount": "0.00",
                "is_active": true
            }),
        )
        .await;
    promo.assert_created();
    let promo_id = promo.json()["id"].as_str().unwrap().to_owned();
    admin
        .patch(
            &format!("/api/promo-codes/{promo_id}"),
            &json!({ "is_active": false }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "is_active": false }));

    claire
        .patch(
            &format!("/api/reviews/{REVIEW_CLAIRE_ID}"),
            &json!({ "title": "Updated review title", "rating": 5 }),
        )
        .await
        .assert_ok()
        .assert_json_contains(&json!({ "title": "Updated review title" }));

    let cart_id = claire.get("/api/cart").await.json()["cart_id"]
        .as_str()
        .unwrap()
        .to_owned();

    claire
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{var_id}"),
                "quantity": 5
            }),
        )
        .await
        .assert_status(reqwest::StatusCode::UNPROCESSABLE_ENTITY);

    let missing_item_id = Uuid::now_v7();
    claire
        .patch(
            &format!("/api/cart-items/{missing_item_id}"),
            &json!({ "quantity": 2 }),
        )
        .await
        .assert_hydra_error(404);
    claire
        .delete(&format!("/api/cart-items/{missing_item_id}"))
        .await
        .assert_hydra_error(404);

    let cart_item = claire
        .post(
            "/api/cart-items",
            &json!({
                "variant": format!("/api/variants/{var_id}"),
                "quantity": 1
            }),
        )
        .await;
    cart_item.assert_created();
    let cart_item_id = cart_item.json()["id"].as_str().unwrap().to_owned();
    claire
        .post(
            &format!("/api/carts/{cart_id}/checkout"),
            &json!({
                "shipping_address": format!("/api/addresses/{ADDR_CLAIRE_HOME_ID}"),
                "promo_code": "DOESNOTEXIST"
            }),
        )
        .await
        .assert_status(reqwest::StatusCode::UNPROCESSABLE_ENTITY);

    claire
        .delete(&format!("/api/cart-items/{cart_item_id}"))
        .await
        .assert_no_content();
    admin
        .delete(&format!("/api/promo-codes/{promo_id}"))
        .await
        .assert_no_content();
    admin
        .delete(&format!("/api/variants/{var_id}"))
        .await
        .assert_no_content();
    admin
        .delete(&format!("/api/products/{prod_id}"))
        .await
        .assert_no_content();
    admin
        .delete(&format!("/api/collections/{col_id}"))
        .await
        .assert_no_content();
    admin
        .delete(&format!("/api/categories/{category_id}"))
        .await
        .assert_no_content();
}

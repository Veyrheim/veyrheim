//! End-to-end integration tests verifying `TestClient`, `InMemoryStore`, `StaticFixtureProvider`,
//! and JSON-LD/Hydra/Schema assertions in `veyrheim-test`.

use garde::Validate;
use serde_json::json;
use uuid::Uuid;
use veyrheim_core::{ApiError, AuthRequest, Authenticator, Principal};
use veyrheim_http::App;
use veyrheim_macros::ApiResource;
use veyrheim_test::{InMemoryStore, StaticFixtureProvider, TestClient};

#[derive(ApiResource, Validate, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Gadget",
    path = "/gadgets",
    types = ["https://schema.org/Product"],
    provider = InMemoryStore<Gadget>,
    processor = InMemoryStore<Gadget>,
    pagination(items_per_page = 2),
    validate,
    operations(
        get,
        get_collection,
        post(security = "is_authenticated()"),
        put,
        patch,
        delete,
    ),
)]
struct Gadget {
    #[api(read, identifier)]
    #[garde(skip)]
    id: Uuid,
    #[api(read, write)]
    #[garde(length(min = 2))]
    name: String,
    #[api(read, write)]
    #[garde(skip)]
    notes: Option<String>,
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Notice",
    path = "/notices",
    provider = StaticFixtureProvider<Notice>,
    operations(get, get_collection),
)]
struct Notice {
    #[api(read, identifier)]
    id: i32,
    #[api(read)]
    message: String,
}

#[derive(Clone, Debug)]
struct FixedTokenAuth;

impl Authenticator for FixedTokenAuth {
    fn authenticate(
        &self,
        req: &AuthRequest,
    ) -> impl std::future::Future<Output = Result<Option<Principal>, ApiError>> + Send {
        let user = req.bearer_token().and_then(|token| {
            (token == "secret-token")
                .then(|| Principal::new("tester", vec!["ROLE_USER".to_owned()]))
        });
        std::future::ready(Ok(user))
    }
}

#[tokio::test]
async fn test_client_in_memory_store_auth_validation_and_pagination() {
    let store = InMemoryStore::<Gadget>::with_uuid_v7(|g, id| g.id = id);
    let notices = StaticFixtureProvider::new(vec![
        Notice {
            id: 1,
            message: "Maintenance tonight".to_owned(),
        },
        Notice {
            id: 2,
            message: "New release live".to_owned(),
        },
    ]);

    let app = App::new()
        .authenticator(FixedTokenAuth)
        .provider(store.clone())
        .provider(notices)
        .resource::<Gadget>()
        .resource::<Notice>()
        .build()
        .expect("build app");

    let anon = TestClient::from_app(app);
    let authed = anon.with_bearer_token("secret-token");

    // 1. Anonymous POST is rejected with 401 hydra:Error
    anon.post("/gadgets", &json!({ "name": "Compass" }))
        .await
        .assert_unauthorized()
        .assert_hydra_error(401);

    // 2. Invalid name triggers 422 ConstraintViolation
    authed
        .post("/gadgets", &json!({ "name": "X" }))
        .await
        .assert_constraint_violation("name");

    // 3. Strict content negotiation check: Accept: application/xml -> 406
    anon.get_with_headers("/gadgets", &[("accept", "application/xml")])
        .await
        .assert_not_acceptable();

    // 4. Create 3 gadgets with authenticated client
    let created = authed
        .post("/gadgets", &json!({ "name": "Compass", "notes": "Brass" }))
        .await;
    created
        .assert_created()
        .assert_jsonld_content_type()
        .assert_hydra_link_header("/docs.jsonld")
        .assert_matches_resource_schema::<Gadget>()
        .assert_json_contains(&json!({
            "@context": "/contexts/Gadget",
            "@type": "https://schema.org/Product",
            "name": "Compass",
            "notes": "Brass"
        }));

    let iri = created.json()["@id"].as_str().unwrap().to_owned();

    authed
        .post("/gadgets", &json!({ "name": "Sextant" }))
        .await
        .assert_created();
    authed
        .post("/gadgets", &json!({ "name": "Astrolabe" }))
        .await
        .assert_created();

    // 5. Collection page 1 has 2 items, total 3, and a valid hydra:view pointing to page 2
    anon.get("/gadgets?page=1")
        .await
        .assert_ok()
        .assert_matches_collection_schema::<Gadget>()
        .assert_hydra_collection(Some(3), 2)
        .assert_hydra_view(&json!({
            "hydra:first": "/gadgets?page=1",
            "hydra:next": "/gadgets?page=2",
            "hydra:last": "/gadgets?page=2"
        }));

    // 6. PUT full replacement + PATCH merge patch
    authed
        .put(
            &iri,
            &json!({ "name": "Magnetic Compass", "notes": "Updated" }),
        )
        .await
        .assert_ok()
        .assert_matches_resource_schema::<Gadget>()
        .assert_json_contains(&json!({ "name": "Magnetic Compass", "notes": "Updated" }));

    authed
        .patch(&iri, &json!({ "notes": null }))
        .await
        .assert_ok()
        .assert_matches_resource_schema::<Gadget>()
        .assert_json_contains(&json!({ "name": "Magnetic Compass", "notes": null }));

    // 7. DELETE removes item and subsequent GET returns 404 hydra:Error
    authed.delete(&iri).await.assert_no_content();
    assert_eq!(store.len(), 2);
    anon.get(&iri).await.assert_hydra_error(404);

    // 8. StaticFixtureProvider serves read-only Notice resources
    anon.get("/notices")
        .await
        .assert_ok()
        .assert_matches_collection_schema::<Notice>()
        .assert_hydra_collection(Some(2), 2);
    anon.get("/notices/1")
        .await
        .assert_ok()
        .assert_matches_resource_schema::<Notice>()
        .assert_json_contains(&json!({ "message": "Maintenance tonight" }));
}

#![allow(missing_docs, clippy::unused_async_trait_impl, clippy::too_many_lines)]
#![cfg(all(
    feature = "macros",
    feature = "http",
    feature = "openapi",
    feature = "scalar",
    feature = "auto-discovery",
    feature = "config",
    feature = "cache",
    feature = "test-utils"
))]

use std::any::Any;
use std::sync::{Arc, Mutex};

use veyrheim::test::TestClient;
use veyrheim::{
    ApiError, App, AuthRequest, Authenticator, BuildError, CollectionContext, CollectionProvider,
    HookEvent, HookStage, ItemContext, ItemProvider, LifecycleHook, Page, Principal,
    ProcessContext, Processor, SecurityVoter, VeyrheimConfig, Vote, api_dto, api_resource,
    authenticator, hook, processor, provider, voter,
};

#[derive(Clone)]
struct DemoSecret(String);

#[derive(Clone, Default)]
struct AuditLog(Arc<Mutex<Vec<String>>>);

#[api_resource(
    path = "/api/gadgets",
    tag = "Catalog",
    operations(
        get(provider = GadgetProvider),
        get_collection(provider = GadgetProvider),
        post(
            processor = GadgetProcessor,
            input = CreateGadgetInput,
            output = CreateGadgetOutput,
            security = "is_granted('GADGET_WRITE')",
        ),
    ),
)]
pub struct Gadget {
    pub id: i32,
    #[api(read, write, example = "Brass Compass")]
    #[garde(length(min = 2, max = 80))]
    pub name: String,
}

#[api_resource(path = "/api/gadget-tiers", tag = "Reference")]
pub enum GadgetTier {
    Standard,
    Atelier,
}

#[api_dto(input)]
pub struct CreateGadgetInput {
    #[api(example = "Brass Compass")]
    #[garde(length(min = 2, max = 80))]
    pub name: String,
}

#[api_dto(output)]
pub struct CreateGadgetOutput {
    pub id: i32,
    pub label: String,
}

#[provider]
impl ItemProvider<Gadget> for GadgetProvider {
    async fn provide(&self, ctx: &ItemContext<Gadget>) -> Result<Option<Gadget>, ApiError> {
        Ok(Some(Gadget {
            id: *ctx.id(),
            name: "Brass Compass".to_owned(),
        }))
    }
}

impl CollectionProvider<Gadget> for GadgetProvider {
    fn from_registry(_registry: &veyrheim::StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self))
    }

    async fn provide(&self, _ctx: &CollectionContext<Gadget>) -> Result<Page<Gadget>, ApiError> {
        Ok(Page::numbered(
            vec![Gadget {
                id: 1,
                name: "Brass Compass".to_owned(),
            }],
            1,
            30,
            1,
        ))
    }
}

#[processor]
impl Processor<Gadget, CreateGadgetInput, CreateGadgetOutput> for GadgetProcessor {
    async fn process(
        &self,
        input: CreateGadgetInput,
        _ctx: &ProcessContext<Gadget>,
    ) -> Result<Option<CreateGadgetOutput>, ApiError> {
        Ok(Some(CreateGadgetOutput {
            id: 42,
            label: format!("Created: {}", input.name),
        }))
    }
}

#[authenticator(secret: DemoSecret)]
impl Authenticator for DemoBearerAuth {
    async fn authenticate(&self, request: &AuthRequest) -> Result<Option<Principal>, ApiError> {
        match request.bearer_token() {
            None => Ok(None),
            Some(tok) if tok == self.secret.0 => {
                Ok(Some(Principal::new("user-1", vec!["ROLE_USER".to_owned()])))
            }
            Some(_) => Err(ApiError::unauthorized("Invalid token")),
        }
    }
}

#[voter]
impl SecurityVoter for GadgetWriteVoter {
    fn supports(&self, attribute: &str, resource_type: &'static str) -> bool {
        attribute == "GADGET_WRITE" && resource_type == "Gadget"
    }

    async fn vote(
        &self,
        _attribute: &str,
        _subject: Option<&(dyn Any + Send + Sync)>,
        _previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> Vote {
        if user.is_some() {
            Vote::Granted
        } else {
            Vote::Denied
        }
    }
}

#[hook(priority = 10, log: AuditLog)]
impl LifecycleHook for FirstAuditHook {
    async fn on_event(&self, event: &HookEvent<'_>) -> Result<(), ApiError> {
        if matches!(event.stage, HookStage::PostProcess) {
            self.log
                .0
                .lock()
                .unwrap()
                .push(format!("first:{}", event.operation.name));
        }
        Ok(())
    }
}

#[hook(priority = 1, log: AuditLog)]
impl LifecycleHook for SecondAuditHook {
    async fn on_event(&self, event: &HookEvent<'_>) -> Result<(), ApiError> {
        if matches!(event.stage, HookStage::PostProcess) {
            self.log
                .0
                .lock()
                .unwrap()
                .push(format!("second:{}", event.operation.name));
        }
        Ok(())
    }
}

#[tokio::test]
async fn config_dir_and_full_autowiring_drive_entire_api_end_to_end() {
    let dir = std::env::temp_dir().join(format!("veyrheim_dx_e2e_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(
        dir.join("veyrheim.toml"),
        r#"
[app]
prefix = "/api"
root_redirect = "/api/scalar"

[server]
bind = "127.0.0.1:4123"

[docs]
swagger = "/docs"
scalar = "/scalar"

[docs.scalar_config]
theme = "saturn"
layout = "modern"
show_sidebar = true

[health]
path = "/health"
service = "gadget-api"
version = "2.0.0"

[cache]
purger = "in_memory"
"#,
    )
    .unwrap();

    std::fs::write(
        dir.join("openapi.toml"),
        r#"
title = "Gadget Atelier API"
version = "2.0.0"
entrypoint = true
entrypoint_tag = "Discovery"

[logo]
url = "https://example.com/logo.svg"
alt_text = "Gadget API"

[[tags]]
name = "Catalog"
description = "Gadgets"

[[tag_groups]]
name = "Storefront"
tags = ["Catalog"]

[[security_schemes]]
name = "bearerAuth"
type = "bearer_jwt"
"#,
    )
    .unwrap();

    // Missing required state on discovered services fails fast with a clear diagnostic.
    let missing_err = App::from_config(&dir)
        .expect("load config")
        .build()
        .err()
        .expect("missing DemoSecret must fail");
    assert!(matches!(
        missing_err,
        BuildError::MissingServiceState { .. }
    ));

    let audit_log = AuditLog::default();
    let cfg = VeyrheimConfig::load(&dir).expect("load config");
    let built = App::with_config(&cfg)
        .state(DemoSecret("secret-token".to_owned()))
        .state(audit_log.clone())
        .build()
        .expect("build autowired app");

    assert_eq!(built.bind_addr(), "127.0.0.1:4123");
    let manifest = built.manifest();
    assert!(
        manifest
            .security
            .authenticator
            .as_deref()
            .is_some_and(|s| s.ends_with("DemoBearerAuth"))
    );
    assert_eq!(manifest.security.voters.len(), 1);
    assert_eq!(manifest.container.hooks.len(), 2);
    assert!(manifest.container.hooks[0].ends_with("FirstAuditHook"));
    assert!(manifest.container.hooks[1].ends_with("SecondAuditHook"));

    let client = TestClient::new(built.into_router());

    // Built-in /health endpoint.
    let health = client.get("/health").await;
    assert_eq!(health.status(), 200);
    let health_json = health.json();
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["service"], "gadget-api");
    assert_eq!(health_json["version"], "2.0.0");

    // Built-in root redirect.
    let root = client.get("/").await;
    assert_eq!(root.status(), 307);
    assert_eq!(root.header("location"), Some("/api/scalar"));

    // Branded Scalar UI from TOML config.
    let scalar = client.get("/api/scalar").await;
    assert_eq!(scalar.status(), 200);
    assert!(scalar.text().contains("\"theme\":\"saturn\""));

    // OpenAPI 3.1 includes /health, x-logo, x-tagGroups, and CreateGadgetInput schema.
    let spec = client.get("/api/docs.json").await.json();
    assert_eq!(spec["info"]["title"], "Gadget Atelier API");
    assert_eq!(
        spec["info"]["x-logo"]["url"],
        "https://example.com/logo.svg"
    );
    assert_eq!(spec["x-tagGroups"][0]["name"], "Storefront");
    assert!(spec["paths"]["/health"].is_object());
    assert!(spec["components"]["schemas"]["HealthStatus"].is_object());
    assert!(spec["components"]["schemas"]["CreateGadgetInput"].is_object());

    // Discovered enum resource works without manual `.resource::<GadgetTier>()`.
    let tiers = client.get("/api/gadget-tiers").await;
    assert_eq!(tiers.status(), 200);
    assert_eq!(tiers.json()["hydra:totalItems"], 2);

    // Discovered authenticator + voter enforce security on POST /api/gadgets.
    let unauth = client
        .post("/api/gadgets", &serde_json::json!({ "name": "Dial" }))
        .await;
    assert_eq!(unauth.status(), 401);

    let authed = client.with_bearer_token("secret-token");

    // Auto-injected garde validation rejects 1-char name with 422.
    let invalid = authed
        .post("/api/gadgets", &serde_json::json!({ "name": "x" }))
        .await;
    assert_eq!(invalid.status(), 422);

    // Valid authenticated POST succeeds and runs discovered hooks in priority order.
    let ok = authed
        .post(
            "/api/gadgets",
            &serde_json::json!({ "name": "Pocket Sextant" }),
        )
        .await;
    assert_eq!(ok.status(), 201);
    assert_eq!(ok.json()["label"], "Created: Pocket Sextant");
    assert_eq!(
        *audit_log.0.lock().unwrap(),
        vec![
            "first:post_gadget".to_owned(),
            "second:post_gadget".to_owned()
        ]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

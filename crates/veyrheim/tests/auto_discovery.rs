//! Verifies opt-in `inventory`-based resource auto-discovery via `App::discover_resources()`.

#![cfg(all(feature = "macros", feature = "auto-discovery", feature = "http"))]

use axum::body::Body;
use http::header::ACCEPT;
use http::{Method, Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;
use veyrheim::{ApiResource, App};

/// Auto-discovered status enum resource.
#[derive(ApiResource, Clone, Copy, Debug, PartialEq, Eq)]
#[api(
    short_name = "DiscoveredStatus",
    path = "/discovered-statuses",
    description = "Auto-discovered enum resource."
)]
pub enum DiscoveredStatus {
    /// Service is ready to handle requests.
    Ready,
    /// Service is currently busy.
    Busy,
}

#[tokio::test]
async fn discover_resources_mounts_inventory_submitted_resources() {
    let built = App::new()
        .discover_resources()
        .build()
        .expect("build with auto-discovery");
    assert!(
        built
            .resources()
            .iter()
            .any(|r| r.short_name == "DiscoveredStatus")
    );

    let router = built.into_router();
    let resp = router
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/discovered-statuses")
                .header(ACCEPT, "application/ld+json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["hydra:totalItems"], 2);
}

//! Customer-facing `OpenAPI` 3.1 configuration, document customization, Scalar UI branding, and
//! health-check endpoint for **Korsholm Atelier**.

use axum::Json;
use serde_json::{Value, json};
use veyrheim::openapi::OpenApiInfo;
use veyrheim::openapi::utoipa::openapi::extensions::ExtensionsBuilder;
use veyrheim::openapi::utoipa::openapi::path::{HttpMethod, OperationBuilder, PathItem};
use veyrheim::openapi::utoipa::openapi::response::{ResponseBuilder, ResponsesBuilder};
use veyrheim::openapi::utoipa::openapi::schema::{ObjectBuilder, SchemaType, Type};
use veyrheim::openapi::utoipa::openapi::{Content, OpenApi, Ref, Schema};

/// API version matching `Cargo.toml`.
pub const API_VERSION: &str = env!("CARGO_PKG_VERSION");

const API_DESCRIPTION: &str = r"# Korsholm Atelier Commerce API

Production JSON-LD / Hydra REST API powering the **Korsholm Atelier** ready-to-wear clothing storefront, customer accounts, shopping bag, promotional campaigns, order fulfillment, and warehouse inventory.

## Quickstart for integrators

1. **Authenticate** via `POST /api/auth/login` or `POST /api/auth/register` to obtain a signed JWT bearer token.
2. Click **Authorize** above and paste the token (`Bearer` prefix is added automatically).
3. **Browse the catalog** using `GET /api/products`, `GET /api/categories`, `GET /api/collections`, and `GET /api/products/{product_id}/variants`.
4. **Shop & Checkout**: add SKUs via `POST /api/cart-items`, inspect live totals via `GET /api/cart`, validate a discount via `POST /api/promo-codes/validate`, and place an order atomically via `POST /api/carts/{id}/checkout`.

## Media types & hypermedia

- Standard requests & responses use `application/ld+json` (JSON-LD 1.1 with Hydra collections, pagination views, and IRI templates).
- Partial updates (`PATCH`) use `application/merge-patch+json` (RFC 7396).
- Validation failures return `422 Unprocessable Entity` with a `ConstraintViolation` payload listing each `propertyPath` and `message`.

## Sandbox & local testing

See the project `README.md` for seeded local development credentials and sample promotional codes.
";

/// Builds the customer-ready [`OpenApiInfo`] metadata, servers, tags, and security schemes.
pub fn build_openapi_info() -> OpenApiInfo {
    OpenApiInfo::new("Korsholm Atelier Commerce API", API_VERSION)
        .with_description(API_DESCRIPTION)
        .with_terms_of_service("https://korsholm.studio/terms")
        .with_contact(
            Some("Korsholm Atelier API Engineering"),
            Some("https://korsholm.studio/developers"),
            Some("api@korsholm.studio"),
        )
        .with_license("MIT", Some("https://opensource.org/licenses/MIT"))
        .with_external_docs(
            "https://korsholm.studio/developers/guides",
            Some("Storefront integration guides, webhooks, and SDK documentation"),
        )
        .with_server("http://127.0.0.1:3000", Some("Local development server"))
        .with_server("https://staging-api.korsholm.studio", Some("Staging sandbox"))
        .with_server("https://api.korsholm.studio", Some("Production"))
        .with_tag(
            "Authentication",
            Some("Register customer accounts, sign in with email and password, and inspect the active JWT session."),
        )
        .with_tag(
            "Catalog",
            Some("Browse ready-to-wear garments, departments, and seasonal capsules. Publicly readable and HTTP-cached with strong ETags."),
        )
        .with_tag(
            "Inventory",
            Some("Inspect size/color SKUs and real-time stock quantities; staff can adjust stock levels atomically."),
        )
        .with_tag(
            "Promotions",
            Some("Validate promotional codes against cart subtotals and manage active campaigns."),
        )
        .with_tag(
            "Shopping Cart",
            Some("Manage the authenticated customer's shopping bag, line items, and transactional checkout."),
        )
        .with_tag(
            "Orders",
            Some("Track order history, line-item snapshots, customer cancellations with stock restoration, and staff fulfillment transitions."),
        )
        .with_tag(
            "Customer Account",
            Some("Manage shipping addresses and staff customer directory records."),
        )
        .with_tag(
            "Reviews",
            Some("Read and submit garment fit and quality reviews with automatic verified-purchase badges."),
        )
        .with_tag(
            "Reference",
            Some("Canonical read-only JSON-LD lookup tables for order statuses and clothing sizes."),
        )
        .with_tag(
            "Operations",
            Some("Service health and readiness probes."),
        )
        .with_tag(
            "Discovery",
            Some("Hydra API Entrypoint linking all top-level collections."),
        )
        .with_entrypoint()
        .with_entrypoint_tag("Discovery")
        .with_bearer_jwt_auth("bearerAuth")
}

/// Customizes the generated `OpenAPI` 3.1 specification with the `/health` probe, brand logo,
/// and ReDoc/Scalar `x-tagGroups` sidebar organization.
pub fn customize_openapi(doc: &mut OpenApi) {
    let health_schema = Schema::Object(
        ObjectBuilder::new()
            .description(Some("Service health status payload."))
            .property(
                "status",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["ok"]),
            )
            .property(
                "service",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples(["korsholm-api"]),
            )
            .property(
                "version",
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .examples([API_VERSION]),
            )
            .required("status")
            .required("service")
            .required("version")
            .build(),
    );

    if let Some(components) = doc.components.as_mut() {
        components
            .schemas
            .insert("HealthStatus".to_owned(), health_schema.into());
    }

    let health_op = OperationBuilder::new()
        .operation_id(Some("get_health"))
        .summary(Some("Check API service health"))
        .description(Some(
            "Returns `200 OK` when the HTTP server is ready to accept traffic.",
        ))
        .tag("Operations")
        .responses(
            ResponsesBuilder::new()
                .response(
                    "200",
                    ResponseBuilder::new()
                        .description("Service is healthy")
                        .content(
                            "application/json",
                            Content::new(Some(Ref::from_schema_name("HealthStatus"))),
                        )
                        .build(),
                )
                .build(),
        )
        .build();

    doc.paths.paths.insert(
        "/health".to_owned(),
        PathItem::new(HttpMethod::Get, health_op),
    );

    doc.info.extensions = Some(
        ExtensionsBuilder::new()
            .add(
                "x-logo",
                json!({
                    "url": "https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg",
                    "altText": "Korsholm Atelier API"
                }),
            )
            .build(),
    );

    doc.extensions = Some(
        ExtensionsBuilder::new()
            .add(
                "x-tagGroups",
                json!([
                    {
                        "name": "Storefront",
                        "tags": ["Catalog", "Inventory", "Reviews", "Promotions"]
                    },
                    {
                        "name": "Checkout & Orders",
                        "tags": ["Shopping Cart", "Orders"]
                    },
                    {
                        "name": "Account & Auth",
                        "tags": ["Authentication", "Customer Account"]
                    },
                    {
                        "name": "Reference & Operations",
                        "tags": ["Reference", "Discovery", "Operations"]
                    }
                ]),
            )
            .build(),
    );
}

/// Branded Scalar interactive reference HTML template configured for JSON-LD commerce workflows.
pub const SCALAR_HTML: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <title>$title — Interactive API Reference</title>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <style>
      body { margin: 0; }
    </style>
  </head>
  <body>
    <script
      id="api-reference"
      type="application/json"
      data-configuration='{"theme":"saturn","layout":"modern","defaultHttpClient":{"targetKey":"js","clientKey":"fetch"},"showSidebar":true}'
    >$spec</script>
    <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference"></script>
  </body>
</html>
"#;

/// Axum handler for `GET /health`.
pub async fn health_handler() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "korsholm-api",
        "version": API_VERSION
    }))
}

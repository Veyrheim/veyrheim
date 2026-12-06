//! Hydra, JSON Schema Draft 2020-12, OpenAPI 3.1, and interactive documentation UI route
//! mounting helpers for [`super::App`].

use std::sync::Arc;

use axum::Router;
use axum::response::IntoResponse;
use axum::routing::get;
use http::HeaderMap;
use serde_json::Value;

use crate::core::{ResourceMetadata, StatusCode};
use crate::http::handlers::RuntimeConfig;
use crate::http::negotiation::check_accept;
use crate::http::response::{apply_hydra_link_header, finish_with_prefix, jsonld_bytes_response};
use crate::jsonld::{
    build_constraint_violation_context_document, build_entrypoint_at,
    build_entrypoint_context_document, build_error_context_document,
    build_resource_context_document, join_prefix,
};
use crate::schema::{
    SchemaTarget, build_constraint_violation_json_schema_with_prefix,
    build_hydra_error_json_schema_with_prefix, build_resource_json_schema_with_prefix,
};

pub(crate) fn mount_hydra_routes(
    mut router: Router,
    resources: &[&'static ResourceMetadata],
    entrypoint_path: Option<&str>,
    hydra_docs: &Value,
    occupied_paths: &[String],
    runtime: &RuntimeConfig,
) -> Router {
    let api_prefix = &runtime.api_prefix;
    let hydra_docs_path = &runtime.hydra_docs_path;
    let entrypoint_ctx = join_prefix(api_prefix, "/contexts/Entrypoint");
    if let Some(entry_path) = entrypoint_path
        && !occupied_paths.iter().any(|p| p == entry_path)
    {
        let doc = build_entrypoint_at(resources, entry_path, &entrypoint_ctx);
        router = mount_static_jsonld(router, entry_path, &doc, runtime);
    }

    router = mount_static_jsonld(
        router,
        &entrypoint_ctx,
        &build_entrypoint_context_document(resources, hydra_docs_path),
        runtime,
    );
    router = mount_static_jsonld(
        router,
        &join_prefix(api_prefix, "/contexts/Error"),
        &build_error_context_document(hydra_docs_path),
        runtime,
    );
    router = mount_static_jsonld(
        router,
        &join_prefix(api_prefix, "/contexts/ConstraintViolation"),
        &build_constraint_violation_context_document(hydra_docs_path),
        runtime,
    );

    for resource in resources {
        let path = join_prefix(api_prefix, &format!("/contexts/{}", resource.short_name));
        let doc = build_resource_context_document(resource, hydra_docs_path);
        router = mount_static_jsonld(router, &path, &doc, runtime);
    }

    if !occupied_paths.iter().any(|p| p == hydra_docs_path.as_ref()) {
        router = mount_static_jsonld(router, hydra_docs_path, hydra_docs, runtime);
    }

    router
}

fn mount_static_jsonld(router: Router, path: &str, doc: &Value, runtime: &RuntimeConfig) -> Router {
    let bytes: Arc<[u8]> = Arc::from(serde_json::to_vec(doc).unwrap_or_else(|_| b"{}".to_vec()));
    let negotiation = runtime.negotiation;
    let link_header = runtime.hydra_link_header.clone();
    let api_prefix = Arc::clone(&runtime.api_prefix);

    router.route(
        path,
        get(move |headers: HeaderMap| {
            let bytes = Arc::clone(&bytes);
            let link_header = link_header.clone();
            let api_prefix = Arc::clone(&api_prefix);
            async move {
                let res = check_accept(&headers, negotiation)
                    .map(|()| jsonld_bytes_response(StatusCode::OK, bytes.to_vec()));
                finish_with_prefix(res, link_header.as_ref(), &api_prefix)
            }
        }),
    )
}

pub(crate) fn mount_json_schema_routes(
    mut router: Router,
    resources: &[&'static ResourceMetadata],
    api_prefix: &str,
    runtime: &RuntimeConfig,
) -> Router {
    for resource in resources {
        let path = join_prefix(
            api_prefix,
            &format!("/schemas/{}.json", resource.short_name),
        );
        let doc = build_resource_json_schema_with_prefix(resource, SchemaTarget::Item, api_prefix);
        router = mount_static_schema_json(router, &path, &doc, runtime);
    }

    router = mount_static_schema_json(
        router,
        &join_prefix(api_prefix, "/schemas/HydraError.json"),
        &build_hydra_error_json_schema_with_prefix(api_prefix),
        runtime,
    );
    router = mount_static_schema_json(
        router,
        &join_prefix(api_prefix, "/schemas/ConstraintViolation.json"),
        &build_constraint_violation_json_schema_with_prefix(api_prefix),
        runtime,
    );

    router
}

fn mount_static_schema_json(
    router: Router,
    path: &str,
    doc: &Value,
    runtime: &RuntimeConfig,
) -> Router {
    let bytes: Arc<[u8]> = Arc::from(serde_json::to_vec(doc).unwrap_or_else(|_| b"{}".to_vec()));
    let link_header = runtime.hydra_link_header.clone();

    router.route(
        path,
        get(move || {
            let bytes = Arc::clone(&bytes);
            let link_header = link_header.clone();
            async move {
                let mut resp = (
                    [(
                        http::header::CONTENT_TYPE,
                        "application/schema+json; charset=utf-8",
                    )],
                    bytes.to_vec(),
                )
                    .into_response();
                apply_hydra_link_header(&mut resp, link_header.as_ref());
                resp
            }
        }),
    )
}

#[cfg(feature = "redoc")]
const REDOC_ESM_HTML: &str = r#"<!DOCTYPE html>
<html>
  <head>
    <title>ReDoc</title>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <style>
      body {
        margin: 0;
        padding: 0;
      }
    </style>
  </head>
  <body>
    <div id="redoc-container"></div>
    <script type="module">
      import * as RedocModule from "https://cdn.redoc.ly/redoc/latest/bundles/redoc.standalone.js";
      const init = RedocModule.init ?? RedocModule.default?.init ?? window.Redoc?.init;
      init($spec, $config, document.getElementById("redoc-container"));
    </script>
  </body>
</html>
"#;

#[cfg(feature = "redoc")]
pub(crate) fn render_redoc_html(title: &str) -> String {
    let escaped = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    REDOC_ESM_HTML.replace("<title>ReDoc</title>", &format!("<title>{escaped}</title>"))
}

#[cfg(feature = "openapi")]
pub(crate) fn mount_openapi_routes(
    router: Router,
    ui_path: &str,
    spec_path: &str,
    spec: &crate::openapi::utoipa::openapi::OpenApi,
) -> Router {
    #[cfg(feature = "swagger-ui")]
    {
        // `SwaggerUi::url` serves BOTH the OpenAPI JSON at `spec_path` AND Swagger UI at `ui_path`.
        router.merge(
            utoipa_swagger_ui::SwaggerUi::new(ui_path.to_owned())
                .url(spec_path.to_owned(), spec.clone())
                .config(
                    utoipa_swagger_ui::Config::default()
                        .persist_authorization(true)
                        .filter(true)
                        .try_it_out_enabled(true)
                        .display_request_duration(true)
                        .deep_linking(true)
                        .doc_expansion("list"),
                ),
        )
    }

    #[cfg(not(feature = "swagger-ui"))]
    {
        let _ = ui_path;
        let json_bytes = serde_json::to_vec(spec).unwrap_or_else(|_| b"{}".to_vec());
        router.route(
            spec_path,
            get(move || {
                let bytes = json_bytes.clone();
                async move { ([(http::header::CONTENT_TYPE, "application/json")], bytes) }
            }),
        )
    }
}

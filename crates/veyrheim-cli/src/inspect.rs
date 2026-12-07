//! Application introspection via live OpenAPI/Hydra endpoints, compiled binary `AppHook`
//! execution, or static `syn` AST scanning of `#[derive(ApiResource)]` structs.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use syn::{Fields, Item, ItemStruct, Type};
use veyrheim::core::{
    AppManifest, ContainerManifest, EndpointsManifest, FilterManifest, MANIFEST_ARG,
    MANIFEST_ENV_VAR, MANIFEST_FRAMED_ENV_VAR, MANIFEST_SCHEMA_VERSION, ManifestSource,
    OperationManifest, PropertyManifest, ResourceManifest, RouteKind, RouteManifest,
    SecurityManifest,
};

use crate::project::ProjectContext;
use crate::project_index::{consume_unknown_meta, parse_lit_str, type_to_compact_string};

/// Options controlling how [`inspect_project`] obtains an [`AppManifest`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InspectOptions {
    /// Optional live server base URL or direct OpenAPI JSON URL.
    pub url: Option<String>,
    /// Optional Cargo workspace package name override.
    pub package: Option<String>,
    /// Optional Cargo binary target name override.
    pub bin: Option<String>,
    /// Skip compiled binary execution and scan Rust source files statically.
    pub static_only: bool,
    /// When running the compiled binary, only use an already-built binary in `target/`.
    pub no_build: bool,
}

/// Result of inspecting a Veyrheim project.
#[derive(Debug, Clone)]
pub struct InspectResult {
    /// Reconstructed or emitted application manifest.
    pub manifest: AppManifest,
    /// Non-fatal warnings (for example fallback from `AppHook` to static source scanning).
    pub warnings: Vec<String>,
}

/// Inspects a Veyrheim project using the highest-fidelity available source:
/// live OpenAPI/Hydra URL -> compiled binary `AppHook` -> static `syn` AST scan.
///
/// # Errors
///
/// Returns an error if a live URL fetch fails or if static source scanning fails.
pub async fn inspect_project(
    project: &ProjectContext,
    opts: &InspectOptions,
) -> Result<InspectResult> {
    if let Some(url) = opts.url.as_deref() {
        let (openapi, hydra_docs) = fetch_live_documents(url).await?;
        let manifest = manifest_from_openapi(&openapi, hydra_docs.as_ref())?;
        return Ok(InspectResult {
            manifest,
            warnings: Vec::new(),
        });
    }

    let mut warnings = Vec::new();
    if !opts.static_only {
        match run_app_hook(project, opts).await {
            Ok(manifest) => {
                return Ok(InspectResult { manifest, warnings });
            }
            Err(err) => {
                warnings.push(format!(
                    "compiled app introspection failed ({err}); falling back to static source scan"
                ));
            }
        }
    }

    let manifest = inspect_static(project)?;
    Ok(InspectResult { manifest, warnings })
}

async fn fetch_live_documents(url: &str) -> Result<(Value, Option<Value>)> {
    let client = reqwest::Client::new();
    let trimmed = url.trim_end_matches('/');

    let is_json_url = std::path::Path::new(trimmed)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    let openapi_candidates = if is_json_url {
        vec![trimmed.to_owned()]
    } else {
        vec![
            format!("{trimmed}/docs.json"),
            format!("{trimmed}/api/docs.json"),
        ]
    };

    let mut openapi = None;
    let mut last_err = None;
    for candidate in &openapi_candidates {
        match fetch_json(&client, candidate).await {
            Ok(doc) => {
                openapi = Some(doc);
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }

    let Some(openapi) = openapi else {
        return Err(last_err
            .unwrap_or_else(|| anyhow::anyhow!("failed to fetch OpenAPI document from `{url}`")));
    };

    let hydra_candidates = if is_json_url {
        let base = trimmed.trim_end_matches(".json");
        vec![format!("{base}.jsonld")]
    } else {
        vec![
            format!("{trimmed}/docs.jsonld"),
            format!("{trimmed}/api/docs.jsonld"),
        ]
    };

    let mut hydra_docs = None;
    for candidate in &hydra_candidates {
        if let Ok(doc) = fetch_json(&client, candidate).await {
            hydra_docs = Some(doc);
            break;
        }
    }

    Ok((openapi, hydra_docs))
}

async fn fetch_json(client: &reqwest::Client, url: &str) -> Result<Value> {
    let response = client
        .get(url)
        .header("Accept", "application/json, application/ld+json")
        .send()
        .await
        .with_context(|| format!("failed to GET `{url}`"))?;
    if !response.status().is_success() {
        bail!("GET `{url}` returned HTTP {}", response.status());
    }
    response
        .json::<Value>()
        .await
        .with_context(|| format!("failed to parse JSON from `{url}`"))
}

async fn run_app_hook(project: &ProjectContext, opts: &InspectOptions) -> Result<AppManifest> {
    let mut cmd = if opts.no_build {
        let bin_name = opts
            .bin
            .as_deref()
            .or(project.bin_name.as_deref())
            .or(project.package_name.as_deref())
            .ok_or_else(|| anyhow::anyhow!("unable to determine binary name for `--no-build`"))?;
        let binary_path = find_prebuilt_binary(project, bin_name).ok_or_else(|| {
            anyhow::anyhow!(
                "prebuilt binary `{bin_name}` not found in `target/debug` or `target/release`"
            )
        })?;
        let mut c = tokio::process::Command::new(binary_path);
        c.arg(MANIFEST_ARG);
        c
    } else {
        let mut c = tokio::process::Command::new("cargo");
        c.arg("run").arg("--quiet");
        let manifest_path = project
            .workspace_root
            .as_ref()
            .map_or_else(|| project.manifest_path.clone(), |ws| ws.join("Cargo.toml"));
        c.arg("--manifest-path").arg(manifest_path);
        if let Some(pkg) = opts.package.as_deref().or(project.package_name.as_deref()) {
            c.arg("--package").arg(pkg);
        }
        if let Some(bin) = opts.bin.as_deref().or(project.bin_name.as_deref()) {
            c.arg("--bin").arg(bin);
        }
        c.arg("--").arg(MANIFEST_ARG);
        c
    };

    project.apply_env_to_tokio_command(&mut cmd);
    cmd.env(MANIFEST_ENV_VAR, "1")
        .env(MANIFEST_FRAMED_ENV_VAR, "1")
        .env("RUST_LOG", "off");

    let output = cmd
        .output()
        .await
        .context("failed to execute project binary for introspection")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("process exited with {}: {}", output.status, stderr.trim());
    }

    AppManifest::extract_from_output(&stdout)
        .context("binary output did not contain a valid AppManifest JSON payload")
}

fn find_prebuilt_binary(project: &ProjectContext, bin_name: &str) -> Option<PathBuf> {
    let target_root = project
        .workspace_root
        .as_deref()
        .unwrap_or(&project.root)
        .join("target");
    let exe_name = if cfg!(windows) {
        format!("{bin_name}.exe")
    } else {
        bin_name.to_owned()
    };

    for profile in ["debug", "release"] {
        let candidate = target_root.join(profile).join(&exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Converts a live OpenAPI 3.1 JSON document (and optional Hydra documentation) into an
/// [`AppManifest`].
///
/// # Errors
///
/// Returns an error if `openapi` is not a JSON object.
#[allow(clippy::too_many_lines)]
pub fn manifest_from_openapi(openapi: &Value, hydra_docs: Option<&Value>) -> Result<AppManifest> {
    let Some(root) = openapi.as_object() else {
        bail!("OpenAPI document must be a JSON object");
    };

    let info = root.get("info").and_then(Value::as_object);
    let title = info
        .and_then(|i| i.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Veyrheim API")
        .to_owned();
    let version = info
        .and_then(|i| i.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("0.0.0")
        .to_owned();
    let description = info
        .and_then(|i| i.get("description"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let mut routes = Vec::new();
    let mut resource_ops: BTreeMap<String, Vec<OperationManifest>> = BTreeMap::new();
    let mut resource_paths: BTreeMap<String, String> = BTreeMap::new();

    if let Some(paths) = root.get("paths").and_then(Value::as_object) {
        for (path, path_item) in paths {
            let Some(methods) = path_item.as_object() else {
                continue;
            };
            for (method, op_val) in methods {
                let upper = method.to_ascii_uppercase();
                if !matches!(
                    upper.as_str(),
                    "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
                ) {
                    continue;
                }
                let Some(op_obj) = op_val.as_object() else {
                    continue;
                };

                let tag = op_obj
                    .get("tags")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let name = op_obj
                    .get("operationId")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("{upper} {path}"), ToOwned::to_owned);
                let summary = op_obj
                    .get("summary")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let deprecated = op_obj
                    .get("deprecated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let status_code = extract_success_status(op_obj, &upper);

                routes.push(RouteManifest {
                    method: upper.clone(),
                    path: path.clone(),
                    name: name.clone(),
                    kind: RouteKind::ResourceOperation,
                    resource: tag.clone(),
                    handler: None,
                    security: None,
                    deprecated,
                    status_code,
                    summary: summary.clone(),
                });

                if let Some(res_name) = tag {
                    resource_paths
                        .entry(res_name.clone())
                        .or_insert_with(|| base_path_from_uri(path));
                    resource_ops
                        .entry(res_name)
                        .or_default()
                        .push(OperationManifest {
                            name,
                            kind: infer_op_kind(&upper, path).to_owned(),
                            method: upper,
                            uri_template: path.clone(),
                            status_code,
                            provider_type: None,
                            processor_type: None,
                            summary,
                            deprecated,
                            deprecation_reason: None,
                            sunset: None,
                            is_subresource: false,
                            messenger: false,
                            security: None,
                            security_post_denormalize: None,
                            cache_headers: None,
                        });
                }
            }
        }
    }

    let schemas = root
        .get("components")
        .and_then(|c| c.get("schemas"))
        .and_then(Value::as_object);

    let mut resources = Vec::new();
    for (short_name, operations) in resource_ops {
        let schema = schemas.and_then(|s| s.get(&short_name));
        let properties = schema.map_or_else(Vec::new, extract_schema_properties);
        let res_desc = schema
            .and_then(|s| s.get("description"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let base_path = resource_paths
            .get(&short_name)
            .cloned()
            .unwrap_or_else(|| format!("/api/{}", short_name.to_ascii_lowercase()));

        resources.push(ResourceManifest {
            short_name: short_name.clone(),
            rust_type_name: short_name,
            base_path,
            jsonld_types: Vec::new(),
            description: res_desc,
            properties,
            operations,
            filters: Vec::new(),
            default_order: Vec::new(),
            property_filter_enabled: false,
            max_depth: None,
            items_per_page: 30,
            max_items_per_page: 100,
            client_items_per_page: false,
            cursor_pagination: false,
            security: None,
            cache_headers: None,
        });
    }

    Ok(AppManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        source: ManifestSource::LiveOpenApi,
        veyrheim_version: crate::VERSION.to_owned(),
        title,
        version,
        description,
        context_mode: "external".to_owned(),
        allow_json_media_type_alias: true,
        default_cache_headers: None,
        endpoints: EndpointsManifest {
            api_prefix: String::new(),
            entrypoint: Some("/".to_owned()),
            hydra_docs: "/docs.jsonld".to_owned(),
            openapi_spec: Some("/docs.json".to_owned()),
            swagger_ui: None,
            redoc: None,
            scalar: None,
        },
        security: SecurityManifest {
            authenticator: None,
            voters: Vec::new(),
        },
        container: ContainerManifest {
            states: Vec::new(),
            instances: Vec::new(),
            hooks: Vec::new(),
            cache_purger: None,
        },
        resources,
        routes,
        hydra_docs: hydra_docs.cloned(),
        openapi: Some(openapi.clone()),
    })
}

fn extract_success_status(op_obj: &serde_json::Map<String, Value>, method: &str) -> u16 {
    if let Some(responses) = op_obj.get("responses").and_then(Value::as_object) {
        for key in responses.keys() {
            if let Ok(code) = key.parse::<u16>()
                && (200..300).contains(&code)
            {
                return code;
            }
        }
    }
    match method {
        "POST" => 201,
        "DELETE" => 204,
        _ => 200,
    }
}

fn base_path_from_uri(path: &str) -> String {
    if let Some(idx) = path.find("/{") {
        path[..idx].to_owned()
    } else {
        path.to_owned()
    }
}

fn infer_op_kind(method: &str, path: &str) -> &'static str {
    match method {
        "GET" if !path.contains('{') => "get_collection",
        "GET" => "get",
        "POST" => "post",
        "PUT" => "put",
        "PATCH" => "patch",
        "DELETE" => "delete",
        _ => "custom",
    }
}

fn extract_schema_properties(schema: &Value) -> Vec<PropertyManifest> {
    let required_set: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();

    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };

    props
        .iter()
        .map(|(name, prop)| {
            let prop_type = prop
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("string")
                .to_owned();
            let read_only = prop
                .get("readOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let write_only = prop
                .get("writeOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            PropertyManifest {
                name: name.clone(),
                serialized_name: name.clone(),
                rust_type: prop_type.clone(),
                property_type: prop_type,
                iri: None,
                readable: !write_only,
                writable: !read_only,
                identifier: name == "id",
                required: required_set.contains(&name.as_str()),
                nullable: false,
                sortable: false,
                relation: None,
                read_groups: Vec::new(),
                write_groups: Vec::new(),
                security: None,
            }
        })
        .collect()
}

/// Statically scans all Rust source files in `project` for `#[derive(... ApiResource ...)]`
/// structs and synthesizes an [`AppManifest`].
///
/// # Errors
///
/// Returns an error if reading a source file fails.
pub fn inspect_static(project: &ProjectContext) -> Result<AppManifest> {
    let mut resources = Vec::new();
    let mut routes = Vec::new();

    for path in project.find_rust_files() {
        let source = fs::read_to_string(&path)
            .with_context(|| format!("failed to read `{}`", path.display()))?;
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };

        for item in file.items {
            if let Item::Struct(item_struct) = item
                && crate::project_index::is_api_resource(&item_struct.attrs)
            {
                let (res, res_routes) = parse_resource_struct(&item_struct);
                resources.push(res);
                routes.extend(res_routes);
            }
        }
    }

    Ok(AppManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        source: ManifestSource::StaticSource,
        veyrheim_version: project
            .veyrheim_version
            .clone()
            .unwrap_or_else(|| crate::VERSION.to_owned()),
        title: project
            .package_name
            .clone()
            .unwrap_or_else(|| "Veyrheim API".to_owned()),
        version: project
            .package_version
            .clone()
            .unwrap_or_else(|| "0.1.0".to_owned()),
        description: None,
        context_mode: "external".to_owned(),
        allow_json_media_type_alias: true,
        default_cache_headers: None,
        endpoints: EndpointsManifest {
            api_prefix: String::new(),
            entrypoint: Some("/".to_owned()),
            hydra_docs: "/docs.jsonld".to_owned(),
            openapi_spec: Some("/docs.json".to_owned()),
            swagger_ui: None,
            redoc: None,
            scalar: None,
        },
        security: SecurityManifest {
            authenticator: None,
            voters: Vec::new(),
        },
        container: ContainerManifest {
            states: Vec::new(),
            instances: Vec::new(),
            hooks: Vec::new(),
            cache_purger: None,
        },
        resources,
        routes,
        hydra_docs: None,
        openapi: None,
    })
}

#[allow(clippy::too_many_lines)]
fn parse_resource_struct(item: &ItemStruct) -> (ResourceManifest, Vec<RouteManifest>) {
    let struct_name = item.ident.to_string();
    let mut short_name = struct_name.clone();
    let mut base_path = format!("/api/{}s", struct_name.to_ascii_lowercase());
    let mut description = None;
    let mut security = None;
    let mut operations = Vec::new();
    let mut filters = Vec::new();

    for attr in &item.attrs {
        let is_resource_attr = attr.path().is_ident("api")
            || attr
                .path()
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "api_resource");
        if !is_resource_attr {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("short_name") {
                if let Ok(val) = meta.value()
                    && let Ok(lit) = val.parse::<syn::LitStr>()
                {
                    short_name = lit.value();
                }
            } else if meta.path.is_ident("path") {
                if let Ok(val) = meta.value()
                    && let Ok(lit) = val.parse::<syn::LitStr>()
                {
                    base_path = lit.value();
                }
            } else if meta.path.is_ident("description") {
                if let Ok(val) = meta.value()
                    && let Ok(lit) = val.parse::<syn::LitStr>()
                {
                    description = Some(lit.value());
                }
            } else if meta.path.is_ident("security") {
                if let Ok(val) = meta.value()
                    && let Ok(lit) = val.parse::<syn::LitStr>()
                {
                    security = Some(lit.value());
                }
            } else if meta.path.is_ident("operations") {
                let _ = meta.parse_nested_meta(|op_meta| {
                    if let Some(op) = parse_operation_meta(&op_meta, &short_name, &base_path) {
                        operations.push(op);
                    }
                    Ok(())
                });
            } else {
                consume_unknown_meta(&meta);
            }
            Ok(())
        });
    }

    let mut properties = Vec::new();
    if let Fields::Named(fields) = &item.fields {
        for field in &fields.named {
            let Some(ident) = &field.ident else {
                continue;
            };
            let field_name = ident.to_string();
            let rust_type = type_to_compact_string(&field.ty);
            let nullable = rust_type.starts_with("Option<");

            let mut identifier = false;
            let mut readable = false;
            let mut writable = false;
            let mut sortable = false;
            let mut prop_security = None;

            for attr in &field.attrs {
                if !attr.path().is_ident("api") {
                    continue;
                }
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("identifier") {
                        identifier = true;
                    } else if meta.path.is_ident("read") {
                        readable = true;
                    } else if meta.path.is_ident("write") {
                        writable = true;
                    } else if meta.path.is_ident("sortable") {
                        sortable = true;
                    } else if meta.path.is_ident("security") {
                        if let Ok(val) = meta.value()
                            && let Ok(lit) = val.parse::<syn::LitStr>()
                        {
                            prop_security = Some(lit.value());
                        }
                    } else if meta.path.is_ident("filter") {
                        let mut filter_kind = "search".to_owned();
                        let _ = meta.parse_nested_meta(|fmeta| {
                            if let Some(kind_ident) = fmeta.path.get_ident() {
                                let k = kind_ident.to_string();
                                if k != "case_insensitive" && k != "strategy" {
                                    filter_kind = k;
                                }
                            }
                            consume_unknown_meta(&fmeta);
                            Ok(())
                        });
                        filters.push(FilterManifest {
                            variable: field_name.clone(),
                            property: field_name.clone(),
                            kind: filter_kind,
                            required: false,
                        });
                    } else {
                        consume_unknown_meta(&meta);
                    }
                    Ok(())
                });
            }

            properties.push(PropertyManifest {
                name: field_name.clone(),
                serialized_name: field_name,
                rust_type: rust_type.clone(),
                property_type: infer_property_type(&rust_type).to_owned(),
                iri: None,
                readable,
                writable,
                identifier,
                required: writable && !nullable,
                nullable,
                sortable,
                relation: None,
                read_groups: Vec::new(),
                write_groups: Vec::new(),
                security: prop_security,
            });
        }
    }

    let routes = operations
        .iter()
        .map(|op| RouteManifest {
            method: op.method.clone(),
            path: op.uri_template.clone(),
            name: op.name.clone(),
            kind: if op.is_subresource {
                RouteKind::Subresource
            } else if op.kind == "custom" {
                RouteKind::CustomOperation
            } else {
                RouteKind::ResourceOperation
            },
            resource: Some(short_name.clone()),
            handler: op
                .processor_type
                .clone()
                .or_else(|| op.provider_type.clone()),
            security: op.security.clone().or_else(|| security.clone()),
            deprecated: op.deprecated,
            status_code: op.status_code,
            summary: op.summary.clone(),
        })
        .collect();

    let resource = ResourceManifest {
        short_name,
        rust_type_name: struct_name,
        base_path,
        jsonld_types: Vec::new(),
        description,
        properties,
        operations,
        filters,
        default_order: Vec::new(),
        property_filter_enabled: false,
        max_depth: None,
        items_per_page: 30,
        max_items_per_page: 100,
        client_items_per_page: false,
        cursor_pagination: false,
        security,
        cache_headers: None,
    };

    (resource, routes)
}

fn parse_operation_meta(
    op_meta: &syn::meta::ParseNestedMeta<'_>,
    short_name: &str,
    base_path: &str,
) -> Option<OperationManifest> {
    let kind = op_meta.path.get_ident()?.to_string();
    let (default_method, default_uri, default_status) = match kind.as_str() {
        "get" => ("GET", format!("{base_path}/{{id}}"), 200),
        "get_collection" | "subresource" => ("GET", base_path.to_owned(), 200),
        "post" => ("POST", base_path.to_owned(), 201),
        "put" => ("PUT", format!("{base_path}/{{id}}"), 200),
        "patch" => ("PATCH", format!("{base_path}/{{id}}"), 200),
        "delete" => ("DELETE", format!("{base_path}/{{id}}"), 204),
        "custom" => ("POST", base_path.to_owned(), 200),
        _ => {
            consume_unknown_meta(op_meta);
            return None;
        }
    };

    let mut name = format!("{}_{kind}", short_name.to_ascii_lowercase());
    let mut method = default_method.to_owned();
    let mut uri_template = default_uri;
    let mut status_code = default_status;
    let mut provider_type = None;
    let mut processor_type = None;
    let mut summary = None;
    let mut security = None;
    let mut deprecated = false;

    let _ = op_meta.parse_nested_meta(|inner| {
        if inner.path.is_ident("name") {
            if let Some(s) = parse_lit_str(&inner) {
                name = s;
            }
        } else if inner.path.is_ident("method") {
            if let Some(s) = parse_lit_str(&inner) {
                method = s.to_ascii_uppercase();
            }
        } else if inner.path.is_ident("path") {
            if let Some(s) = parse_lit_str(&inner) {
                uri_template = s;
            }
        } else if inner.path.is_ident("status") {
            if let Ok(val) = inner.value()
                && let Ok(lit) = val.parse::<syn::LitInt>()
                && let Ok(code) = lit.base10_parse::<u16>()
            {
                status_code = code;
            }
        } else if inner.path.is_ident("provider") {
            if let Ok(val) = inner.value()
                && let Ok(ty) = val.parse::<Type>()
            {
                provider_type = Some(type_to_compact_string(&ty));
            }
        } else if inner.path.is_ident("processor") {
            if let Ok(val) = inner.value()
                && let Ok(ty) = val.parse::<Type>()
            {
                processor_type = Some(type_to_compact_string(&ty));
            }
        } else if inner.path.is_ident("summary") {
            summary = parse_lit_str(&inner);
        } else if inner.path.is_ident("security") {
            security = parse_lit_str(&inner);
        } else if inner.path.is_ident("deprecated") {
            deprecated = true;
            consume_unknown_meta(&inner);
        } else {
            consume_unknown_meta(&inner);
        }
        Ok(())
    });

    Some(OperationManifest {
        name,
        is_subresource: kind == "subresource",
        kind,
        method,
        uri_template,
        status_code,
        provider_type,
        processor_type,
        summary,
        deprecated,
        deprecation_reason: None,
        sunset: None,
        messenger: false,
        security,
        security_post_denormalize: None,
        cache_headers: None,
    })
}

fn infer_property_type(rust_type: &str) -> &'static str {
    let inner = rust_type
        .strip_prefix("Option<")
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(rust_type);
    if inner.starts_with("Vec<") {
        return "array";
    }
    if inner.starts_with("Iri<") {
        return "iri";
    }
    match inner {
        "String" | "str" => "string",
        "bool" => "boolean",
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" => {
            "integer"
        }
        "f32" | "f64" => "number",
        "Uuid" => "uuid",
        "Decimal" => "decimal",
        t if t.starts_with("DateTime<") => "date_time",
        _ => "object",
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;
    use veyrheim::core::{MANIFEST_BEGIN_MARKER, MANIFEST_END_MARKER};

    use super::*;

    #[test]
    fn builds_manifest_from_openapi_json() {
        let openapi = json!({
            "openapi": "3.1.0",
            "info": {
                "title": "Bookstore API",
                "version": "1.0.0",
                "description": "Demo catalog"
            },
            "paths": {
                "/api/books": {
                    "get": {
                        "operationId": "book_get_collection",
                        "tags": ["Book"],
                        "summary": "List books",
                        "responses": { "200": { "description": "OK" } }
                    },
                    "post": {
                        "operationId": "book_post",
                        "tags": ["Book"],
                        "responses": { "201": { "description": "Created" } }
                    }
                }
            },
            "components": {
                "schemas": {
                    "Book": {
                        "type": "object",
                        "required": ["title"],
                        "properties": {
                            "id": { "type": "string", "readOnly": true },
                            "title": { "type": "string" }
                        }
                    }
                }
            }
        });

        let manifest = manifest_from_openapi(&openapi, None).unwrap();
        assert_eq!(manifest.source, ManifestSource::LiveOpenApi);
        assert_eq!(manifest.title, "Bookstore API");
        assert_eq!(manifest.routes.len(), 2);
        assert_eq!(manifest.resources.len(), 1);
        assert_eq!(manifest.resources[0].short_name, "Book");
        assert_eq!(manifest.resources[0].properties.len(), 2);
    }

    #[test]
    fn scans_synthetic_rust_source_statically() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_inspect_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"synth\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/widget.rs"),
            r#"
#[derive(ApiResource)]
#[api(
    short_name = "Widget",
    path = "/api/widgets",
    description = "A test widget",
    operations(
        get(provider = WidgetProvider),
        post(processor = CreateWidgetProcessor),
    ),
)]
pub struct Widget {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, sortable, filter(search = "partial"))]
    pub name: String,
}
"#,
        )
        .unwrap();

        let project = ProjectContext::discover(Some(&dir), None).unwrap();
        let manifest = inspect_static(&project).unwrap();
        assert_eq!(manifest.source, ManifestSource::StaticSource);
        assert_eq!(manifest.resources.len(), 1);
        let widget = &manifest.resources[0];
        assert_eq!(widget.short_name, "Widget");
        assert_eq!(widget.base_path, "/api/widgets");
        assert_eq!(widget.operations.len(), 2);
        assert_eq!(widget.properties.len(), 2);
        assert_eq!(widget.filters.len(), 1);
        assert_eq!(manifest.routes.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scans_real_korsholm_api_example_statically() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let project = ProjectContext::discover(Some(workspace_root), Some("korsholm-api")).unwrap();
        let manifest = inspect_static(&project).unwrap();

        assert_eq!(manifest.source, ManifestSource::StaticSource);
        assert!(
            manifest.resources.iter().any(|r| r.short_name == "Product"),
            "expected Product resource in korsholm-api"
        );
        assert!(
            manifest
                .resources
                .iter()
                .any(|r| r.short_name == "Category"),
            "expected Category resource in korsholm-api"
        );
        assert!(
            manifest.routes.iter().any(|r| r.path == "/api/products"),
            "expected /api/products route in korsholm-api"
        );
    }

    #[test]
    fn parses_framed_app_hook_output() {
        let openapi = json!({
            "openapi": "3.1.0",
            "info": { "title": "Hooked", "version": "1.0.0" },
            "paths": {}
        });
        let mut manifest = manifest_from_openapi(&openapi, None).unwrap();
        manifest.source = ManifestSource::AppHook;
        let payload = serde_json::to_string(&manifest).unwrap();
        let noisy = format!(
            "booting...\n{MANIFEST_BEGIN_MARKER}\n{payload}\n{MANIFEST_END_MARKER}\ndone\n"
        );

        let extracted = AppManifest::extract_from_output(&noisy).unwrap();
        assert_eq!(extracted.source, ManifestSource::AppHook);
        assert_eq!(extracted.title, "Hooked");
    }

    #[tokio::test]
    async fn inspect_project_fetches_live_openapi_and_hydra_over_http() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let openapi_body = json!({
            "openapi": "3.1.0",
            "info": { "title": "Live Mock API", "version": "2.0.0" },
            "paths": {
                "/api/items": {
                    "get": {
                        "operationId": "item_get_collection",
                        "tags": ["Item"],
                        "responses": { "200": { "description": "OK" } }
                    }
                }
            },
            "components": {
                "schemas": {
                    "Item": {
                        "type": "object",
                        "properties": { "id": { "type": "string" } }
                    }
                }
            }
        })
        .to_string();
        let hydra_body = json!({
            "@context": "https://www.w3.org/ns/hydra/core",
            "@type": "ApiDocumentation",
            "title": "Live Mock API"
        })
        .to_string();

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let (status, content_type, body) = if req.starts_with("GET /docs.json ") {
                    ("200 OK", "application/json", openapi_body.as_str())
                } else if req.starts_with("GET /docs.jsonld ") {
                    ("200 OK", "application/ld+json", hydra_body.as_str())
                } else {
                    ("404 Not Found", "text/plain", "not found")
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_inspect_live_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"live_mock\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        let project = ProjectContext::discover(Some(&dir), None).unwrap();

        let result = inspect_project(
            &project,
            &InspectOptions {
                url: Some(format!("http://{addr}")),
                ..InspectOptions::default()
            },
        )
        .await
        .unwrap();
        server.await.unwrap();

        assert_eq!(result.manifest.source, ManifestSource::LiveOpenApi);
        assert_eq!(result.manifest.title, "Live Mock API");
        assert!(result.manifest.openapi.is_some());
        assert!(result.manifest.hydra_docs.is_some());
        assert_eq!(result.manifest.routes.len(), 1);

        assert!(manifest_from_openapi(&json!("not-an-object"), None).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_static_handles_security_custom_ops_and_unparseable_files() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_inspect_edge_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"edge_synth\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/broken.rs"), "pub struct {{{ not valid rust").unwrap();
        fs::write(
            dir.join("src/article.rs"),
            r#"
#[derive(ApiResource)]
#[api(
    short_name = "Article",
    path = "/api/articles",
    security = "is_authenticated()",
    operations(
        get_collection(provider = ArticleCollectionProvider),
        get(provider = ArticleItemProvider),
        put(processor = UpdateArticleProcessor, security = "is_granted('ROLE_EDITOR')"),
        patch(processor = PatchArticleProcessor),
        delete(processor = DeleteArticleProcessor, deprecated = true),
    ),
)]
pub struct Article {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write)]
    pub title: String,
}
"#,
        )
        .unwrap();

        let project = ProjectContext::discover(Some(&dir), None).unwrap();
        let manifest = inspect_static(&project).unwrap();
        assert_eq!(manifest.resources.len(), 1);
        let article = &manifest.resources[0];
        assert_eq!(article.operations.len(), 5);
        assert!(article.operations.iter().any(|op| op.deprecated));
        assert!(article.security.is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}

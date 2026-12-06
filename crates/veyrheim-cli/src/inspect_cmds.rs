//! Application inspection, routing, debug, export, cache, and diagnostics commands.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};
use veyrheim::core::{
    AppManifest, CacheManifest, ManifestSource, PURGE_IRIS_ARG, PURGE_IRIS_ENV_VAR,
    ResourceManifest, RouteKind, RouteManifest,
};

use crate::console::Console;
use crate::inspect::InspectResult;
use crate::output::{
    KeyValueSection, OutputFormat, Table, render_command_groups_styled, render_grouped_list_styled,
};
use crate::project::{ProjectContext, ToolchainInfo};
use crate::theme::Theme;

/// Renders all `veyrheim` CLI commands grouped by category with `theme`.
#[must_use]
pub fn render_command_categories_styled(theme: Theme) -> String {
    let groups = crate::resolver::grouped_commands();
    let group_slices: Vec<(&str, &[(&str, &str)])> = groups
        .iter()
        .map(|(name, cmds)| (*name, cmds.as_slice()))
        .collect();
    render_command_groups_styled(&group_slices, theme)
}

/// Renders a grouped listing of all `veyrheim` CLI commands styled with `theme`.
#[must_use]
pub fn run_list_styled(theme: Theme) -> String {
    let groups = crate::resolver::grouped_commands();
    let group_slices: Vec<(&str, &[(&str, &str)])> = groups
        .iter()
        .map(|(name, cmds)| (*name, cmds.as_slice()))
        .collect();
    let mut out = render_grouped_list_styled("Veyrheim CLI", crate::VERSION, &group_slices, theme);
    if theme.is_enabled() {
        out.push('\n');
        out.push_str(&Console::new(theme, false).render_tip(
            "use abbreviations like veyrheim r:l or veyrheim ma:r, or run veyrheim <command> --help for details",
        ));
    }
    out
}

/// Renders a Symfony `about`-style overview styled with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
#[allow(clippy::too_many_lines)]
pub fn render_about_styled(
    project: Option<&ProjectContext>,
    manifest: Option<&AppManifest>,
    warnings: &[String],
    database_url_redacted: Option<&str>,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    let toolchain = ToolchainInfo::detect();

    if format == OutputFormat::Json {
        let payload = json!({
            "veyrheim": {
                "cli_version": crate::VERSION,
                "core_version": manifest.map(|m| m.veyrheim_version.as_str()),
            },
            "project": project.map(|p| json!({
                "name": p.package_name,
                "version": p.package_version,
                "root": p.root,
                "workspace_root": p.workspace_root,
                "bin": p.bin_name,
                "veyrheim_version": p.veyrheim_version,
                "veyrheim_features": p.veyrheim_features,
                "has_orm": p.has_orm,
                "env_files": p.env_files_loaded,
            })),
            "api": manifest.map(|m| json!({
                "source": m.source,
                "title": m.title,
                "version": m.version,
                "description": m.description,
                "context_mode": m.context_mode,
                "allow_json_media_type_alias": m.allow_json_media_type_alias,
                "resources": m.resources.len(),
                "routes": m.routes.len(),
                "endpoints": m.endpoints,
            })),
            "security": manifest.map(|m| &m.security),
            "container": manifest.map(|m| &m.container),
            "environment": {
                "database_url": database_url_redacted,
                "env_files": project.map_or_else(Vec::new, |p| p.env_files_loaded.clone()),
            },
            "toolchain": {
                "rustc": toolchain.rustc_version,
                "cargo": toolchain.cargo_version,
                "os": toolchain.os,
                "arch": toolchain.arch,
            },
            "warnings": warnings,
        });
        return Ok(format!("{}\n", serde_json::to_string_pretty(&payload)?));
    }

    let mut sections = Vec::new();

    let mut veyrheim = KeyValueSection::new("Veyrheim");
    veyrheim.add("CLI Version", crate::VERSION);
    if let Some(m) = manifest {
        veyrheim.add("Core Version", &m.veyrheim_version);
        veyrheim.add("Manifest Source", m.source.to_string());
    }
    sections.push(veyrheim);

    if let Some(p) = project {
        let mut proj = KeyValueSection::new("Project");
        proj.add(
            "Package",
            p.package_name.as_deref().unwrap_or("(workspace)"),
        );
        if let Some(v) = p.package_version.as_deref() {
            proj.add("Version", v);
        }
        proj.add("Root", p.root.display().to_string());
        if let Some(ws) = p.workspace_root.as_deref() {
            proj.add("Workspace", ws.display().to_string());
        }
        if let Some(bin) = p.bin_name.as_deref() {
            proj.add("Binary", bin);
        }
        if !p.veyrheim_features.is_empty() {
            proj.add("Features", p.veyrheim_features.join(", "));
        }
        proj.add("ORM", if p.has_orm { "enabled" } else { "disabled" });
        sections.push(proj);
    }

    if let Some(m) = manifest {
        let mut api = KeyValueSection::new("API");
        api.add("Title", &m.title);
        api.add("Version", &m.version);
        api.add("Resources", m.resources.len().to_string());
        api.add("Routes", m.routes.len().to_string());
        api.add("Context Mode", &m.context_mode);
        api.add("Hydra Docs", &m.endpoints.hydra_docs);
        api.add(
            "OpenAPI",
            m.endpoints.openapi_spec.as_deref().unwrap_or("disabled"),
        );
        sections.push(api);

        let mut sec = KeyValueSection::new("Security");
        sec.add(
            "Authenticator",
            m.security.authenticator.as_deref().unwrap_or("none"),
        );
        sec.add(
            "Voters",
            if m.security.voters.is_empty() {
                "none".to_owned()
            } else {
                m.security.voters.join(", ")
            },
        );
        sections.push(sec);

        let mut container = KeyValueSection::new("Container");
        container.add("States", m.container.states.len().to_string());
        container.add("Instances", m.container.instances.len().to_string());
        container.add("Hooks", m.container.hooks.len().to_string());
        container.add(
            "Cache Purger",
            m.container.cache_purger.as_deref().unwrap_or("none"),
        );
        sections.push(container);
    }

    let mut env = KeyValueSection::new("Environment");
    env.add("DATABASE_URL", database_url_redacted.unwrap_or("not set"));
    if let Some(p) = project {
        let loaded = if p.env_files_loaded.is_empty() {
            "none".to_owned()
        } else {
            p.env_files_loaded
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        env.add("Env Files", loaded);
    }
    sections.push(env);

    let mut tc = KeyValueSection::new("Toolchain");
    tc.add("rustc", &toolchain.rustc_version);
    tc.add("cargo", &toolchain.cargo_version);
    tc.add("Platform", format!("{}/{}", toolchain.os, toolchain.arch));
    sections.push(tc);

    let mut out = KeyValueSection::render_sections_styled(&sections, theme);
    if !warnings.is_empty() {
        if theme.is_enabled() {
            let console = Console::new(theme, false);
            out.push('\n');
            out.push_str(&console.render_section("Warnings"));
            for w in warnings {
                out.push_str(&console.render_warning(w));
            }
        } else {
            out.push_str("\nWarnings:\n");
            for w in warnings {
                let _ = writeln!(out, "  - {w}");
            }
        }
    }
    Ok(out)
}

/// Filter criteria for `veyrheim route:list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteListFilter {
    /// Filter by HTTP method (case-insensitive, e.g. `"GET"`).
    pub method: Option<String>,
    /// Filter by owning resource short name (case-insensitive substring or exact match).
    pub resource: Option<String>,
    /// Filter by path substring.
    pub path: Option<String>,
    /// Filter by [`RouteKind`] string representation.
    pub kind: Option<String>,
    /// Include framework/documentation routes (defaults to `true`).
    pub include_framework: bool,
}

impl Default for RouteListFilter {
    fn default() -> Self {
        Self {
            method: None,
            resource: None,
            path: None,
            kind: None,
            include_framework: true,
        }
    }
}

/// Renders the filtered route table for `veyrheim route:list` styled with `theme` (JSON output is
/// never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_route_list_styled(
    manifest: &AppManifest,
    filter: &RouteListFilter,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    let filtered: Vec<&RouteManifest> = manifest
        .routes
        .iter()
        .filter(|route| route_matches_filter(route, filter))
        .collect();

    if format == OutputFormat::Json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&filtered)?));
    }

    if filtered.is_empty() {
        if theme.is_enabled() {
            return Ok(
                Console::new(theme, false).render_note("No routes matched the given filters.")
            );
        }
        return Ok("No routes matched the given filters.\n".to_owned());
    }

    let count = filtered.len();
    let mut table = Table::new([
        "Method", "Path", "Name", "Kind", "Resource", "Handler", "Security", "Status",
    ]);
    for route in filtered {
        let method = theme.http_method(&route.method);
        let path = theme.highlight_route_path(&route.path);
        let name = if route.deprecated {
            format!("{} {}", route.name, theme.warning("[deprecated]"))
        } else {
            route.name.clone()
        };
        table.add_row([
            method,
            path,
            name,
            route.kind.to_string(),
            route.resource.as_deref().unwrap_or("-").to_owned(),
            route.handler.as_deref().unwrap_or("-").to_owned(),
            route.security.as_deref().unwrap_or("-").to_owned(),
            route.status_code.to_string(),
        ]);
    }
    let mut out = table.render_styled(theme);
    if theme.is_enabled() {
        let _ = writeln!(out, "{}", theme.muted(&format!("Showing {count} route(s)")));
    }
    Ok(out)
}

fn route_matches_filter(route: &RouteManifest, filter: &RouteListFilter) -> bool {
    if !filter.include_framework && is_framework_route(route.kind) {
        return false;
    }
    if let Some(method) = filter.method.as_deref()
        && !route.method.eq_ignore_ascii_case(method.trim())
    {
        return false;
    }
    if let Some(res) = filter.resource.as_deref() {
        let needle = res.trim().to_ascii_lowercase();
        let matches = route
            .resource
            .as_deref()
            .is_some_and(|r| r.to_ascii_lowercase().contains(&needle));
        if !matches {
            return false;
        }
    }
    if let Some(path) = filter.path.as_deref()
        && !route.path.contains(path.trim())
    {
        return false;
    }
    if let Some(kind) = filter.kind.as_deref()
        && !route.kind.to_string().eq_ignore_ascii_case(kind.trim())
    {
        return false;
    }
    true
}

const fn is_framework_route(kind: RouteKind) -> bool {
    matches!(
        kind,
        RouteKind::HydraEntrypoint
            | RouteKind::HydraContext
            | RouteKind::HydraDocs
            | RouteKind::JsonSchema
            | RouteKind::OpenApiSpec
            | RouteKind::DocsUi
    )
}

/// Result of matching a concrete HTTP method and path against [`AppManifest::routes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteMatchResult {
    /// Whether a route matched both method and path.
    pub matched: bool,
    /// Normalized uppercase HTTP method queried.
    pub method: String,
    /// Path queried (query string stripped).
    pub path: String,
    /// Matched route, if any.
    pub route: Option<RouteManifest>,
    /// Extracted URI template parameters `(name, value)` in segment order.
    pub path_params: Vec<(String, String)>,
    /// HTTP methods that matched the same path when `matched` is `false` (405 hint).
    pub allowed_methods: Vec<String>,
}

type BestRouteMatch<'a> = (usize, &'a RouteManifest, Vec<(String, String)>);

/// Matches `method` and `path` against all routes in `manifest`.
///
/// Static literal segments take precedence over `{param}` template segments when multiple routes
/// match the same path.
#[must_use]
pub fn match_route(manifest: &AppManifest, method: &str, path: &str) -> RouteMatchResult {
    let normalized_method = method.trim().to_ascii_uppercase();
    let clean_path = strip_query_and_fragment(path);
    let path_segments = split_segments(clean_path);

    let mut best_match: Option<BestRouteMatch<'_>> = None;
    let mut allowed_methods = Vec::new();

    for route in &manifest.routes {
        let Some((static_score, params)) = match_template(&route.path, &path_segments) else {
            continue;
        };

        if route.method.eq_ignore_ascii_case(&normalized_method) {
            let replace = best_match
                .as_ref()
                .is_none_or(|(best_score, _, _)| static_score > *best_score);
            if replace {
                best_match = Some((static_score, route, params));
            }
        } else if !allowed_methods.contains(&route.method) {
            allowed_methods.push(route.method.clone());
        }
    }

    if let Some((_, route, path_params)) = best_match {
        RouteMatchResult {
            matched: true,
            method: normalized_method,
            path: clean_path.to_owned(),
            route: Some(route.clone()),
            path_params,
            allowed_methods: Vec::new(),
        }
    } else {
        RouteMatchResult {
            matched: false,
            method: normalized_method,
            path: clean_path.to_owned(),
            route: None,
            path_params: Vec::new(),
            allowed_methods,
        }
    }
}

fn strip_query_and_fragment(path: &str) -> &str {
    let without_query = path.split('?').next().unwrap_or(path);
    without_query.split('#').next().unwrap_or(without_query)
}

fn split_segments(path: &str) -> Vec<&str> {
    path.trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect()
}

fn match_template(template: &str, actual: &[&str]) -> Option<(usize, Vec<(String, String)>)> {
    let tpl_segments = split_segments(template);
    if tpl_segments.len() != actual.len() {
        return None;
    }

    let mut static_score = 0usize;
    let mut params = Vec::new();
    for (tpl, act) in tpl_segments.iter().zip(actual.iter()) {
        if let Some(param_name) = tpl.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            params.push((param_name.to_owned(), (*act).to_owned()));
        } else if tpl == act {
            static_score += 1;
        } else {
            return None;
        }
    }
    Some((static_score, params))
}

/// Renders a [`RouteMatchResult`] styled with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_route_match_styled(
    result: &RouteMatchResult,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    if format == OutputFormat::Json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(result)?));
    }

    if let Some(route) = &result.route {
        let mut section = KeyValueSection::new("Matched Route");
        section.add("Method", theme.http_method(&route.method));
        section.add("Path", theme.highlight_route_path(&route.path));
        section.add("Name", &route.name);
        section.add("Kind", route.kind.to_string());
        section.add("Resource", route.resource.as_deref().unwrap_or("-"));
        section.add("Handler", route.handler.as_deref().unwrap_or("-"));
        section.add("Security", route.security.as_deref().unwrap_or("-"));
        section.add("Status", route.status_code.to_string());
        if route.deprecated {
            section.add("Deprecated", theme.warning("yes"));
        }
        if let Some(summary) = route.summary.as_deref() {
            section.add("Summary", summary);
        }

        let mut sections = vec![section];
        if !result.path_params.is_empty() {
            let mut params = KeyValueSection::new("Path Parameters");
            for (k, v) in &result.path_params {
                params.add(k, theme.accent(v));
            }
            sections.push(params);
        }
        return Ok(KeyValueSection::render_sections_styled(&sections, theme));
    }

    if theme.is_enabled() {
        let console = Console::new(theme, false);
        let mut out = console.render_error(&format!(
            "No route matched {} {}.",
            result.method, result.path
        ));
        if !result.allowed_methods.is_empty() {
            out.push_str(&console.render_warning(&format!(
                "405 Method Not Allowed — allowed: {}",
                result.allowed_methods.join(", ")
            )));
        }
        return Ok(out);
    }

    let mut out = format!("No route matched {} {}.\n", result.method, result.path);
    if !result.allowed_methods.is_empty() {
        let _ = writeln!(
            out,
            "405 Method Not Allowed — allowed: {}",
            result.allowed_methods.join(", ")
        );
    }
    Ok(out)
}

/// Renders either a summary table of all resources (`name == None`) or a detailed inspection
/// of a single resource (`name == Some(query)`) styled with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if a named resource is not found or if JSON serialization fails.
pub fn render_debug_resource_styled(
    manifest: &AppManifest,
    name: Option<&str>,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    if let Some(query) = name {
        let resource = find_resource(manifest, query)?;
        if format == OutputFormat::Json {
            return Ok(format!("{}\n", serde_json::to_string_pretty(resource)?));
        }
        return Ok(render_resource_detail_styled(resource, theme));
    }

    if format == OutputFormat::Json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&manifest.resources)?
        ));
    }

    if manifest.resources.is_empty() {
        if theme.is_enabled() {
            return Ok(Console::new(theme, false).render_note("No resources registered."));
        }
        return Ok("No resources registered.\n".to_owned());
    }

    let mut table = Table::new([
        "Short Name",
        "Base Path",
        "Properties",
        "Operations",
        "Filters",
        "Pagination",
        "Security",
        "Cache",
    ]);
    for res in &manifest.resources {
        let pagination = format_pagination_summary(res);
        let cache = res
            .cache_headers
            .as_ref()
            .map_or_else(|| "-".to_owned(), format_cache_summary);
        table.add_row([
            theme.bold(&res.short_name),
            theme.path(&res.base_path),
            res.properties.len().to_string(),
            res.operations.len().to_string(),
            res.filters.len().to_string(),
            pagination,
            res.security.as_deref().unwrap_or("-").to_owned(),
            cache,
        ]);
    }
    Ok(table.render_styled(theme))
}

fn find_resource<'a>(manifest: &'a AppManifest, query: &str) -> Result<&'a ResourceManifest> {
    let trimmed = query.trim();
    if let Some(found) = manifest.resources.iter().find(|r| {
        r.short_name.eq_ignore_ascii_case(trimmed) || r.rust_type_name.eq_ignore_ascii_case(trimmed)
    }) {
        return Ok(found);
    }

    let available: Vec<&str> = manifest
        .resources
        .iter()
        .map(|r| r.short_name.as_str())
        .collect();
    if available.is_empty() {
        bail!("resource `{trimmed}` not found (no resources registered)");
    }
    bail!(
        "resource `{trimmed}` not found (available: {})",
        available.join(", ")
    );
}

fn render_resource_detail_styled(res: &ResourceManifest, theme: Theme) -> String {
    let mut overview = KeyValueSection::new(format!("Resource: {}", res.short_name));
    overview.add("Rust Type", theme.code(&res.rust_type_name));
    overview.add("Base Path", theme.path(&res.base_path));
    if let Some(desc) = res.description.as_deref() {
        overview.add("Description", desc);
    }
    if !res.jsonld_types.is_empty() {
        overview.add("JSON-LD @type", res.jsonld_types.join(", "));
    }
    overview.add("Security", res.security.as_deref().unwrap_or("none"));

    let mut cache_pag = KeyValueSection::new("Cache & Pagination");
    cache_pag.add("Pagination", format_pagination_summary(res));
    cache_pag.add(
        "Client Items/Page",
        if res.client_items_per_page {
            "yes"
        } else {
            "no"
        },
    );
    cache_pag.add(
        "Cursor Pagination",
        if res.cursor_pagination { "yes" } else { "no" },
    );
    cache_pag.add(
        "Property Filter",
        if res.property_filter_enabled {
            "yes"
        } else {
            "no"
        },
    );
    cache_pag.add(
        "Cache Headers",
        res.cache_headers
            .as_ref()
            .map_or_else(|| "none".to_owned(), format_cache_summary),
    );

    let mut out = KeyValueSection::render_sections_styled(&[overview, cache_pag], theme);
    render_resource_properties(res, &mut out, theme);
    render_resource_operations(res, &mut out, theme);
    render_resource_filters(res, &mut out, theme);
    out
}

fn push_sub_heading(out: &mut String, title: &str, theme: Theme) {
    out.push('\n');
    if theme.is_enabled() {
        out.push_str(&Console::new(theme, false).render_section(title));
    } else {
        let _ = writeln!(out, "{title}");
        let _ = writeln!(out, "{}", "-".repeat(title.chars().count()));
    }
}

fn render_resource_properties(res: &ResourceManifest, out: &mut String, theme: Theme) {
    push_sub_heading(out, "Properties", theme);
    if res.properties.is_empty() {
        out.push_str("  (none)\n");
        return;
    }
    let mut tbl = Table::new(["Name", "Type", "Flags", "Sortable", "Security"]);
    for prop in &res.properties {
        let mut flags = Vec::new();
        if prop.identifier {
            flags.push("id");
        }
        if prop.readable {
            flags.push("read");
        }
        if prop.writable {
            flags.push("write");
        }
        if prop.required {
            flags.push("req");
        }
        if prop.nullable {
            flags.push("null");
        }
        tbl.add_row([
            prop.name.clone(),
            theme.code(&prop.rust_type),
            flags.join(","),
            if prop.sortable { "yes" } else { "no" }.to_owned(),
            prop.security.as_deref().unwrap_or("-").to_owned(),
        ]);
    }
    out.push_str(&tbl.render_styled(theme));
}

fn render_resource_operations(res: &ResourceManifest, out: &mut String, theme: Theme) {
    push_sub_heading(out, "Operations", theme);
    if res.operations.is_empty() {
        out.push_str("  (none)\n");
        return;
    }
    let mut tbl = Table::new([
        "Method",
        "URI",
        "Name",
        "Provider",
        "Processor",
        "Status",
        "Security",
    ]);
    for op in &res.operations {
        tbl.add_row([
            theme.http_method(&op.method),
            theme.highlight_route_path(&op.uri_template),
            op.name.clone(),
            op.provider_type.as_deref().unwrap_or("-").to_owned(),
            op.processor_type.as_deref().unwrap_or("-").to_owned(),
            op.status_code.to_string(),
            op.security.as_deref().unwrap_or("-").to_owned(),
        ]);
    }
    out.push_str(&tbl.render_styled(theme));
}

fn render_resource_filters(res: &ResourceManifest, out: &mut String, theme: Theme) {
    push_sub_heading(out, "Filters", theme);
    if res.filters.is_empty() {
        out.push_str("  (none)\n");
        return;
    }
    let mut tbl = Table::new(["Variable", "Property", "Kind", "Required"]);
    for f in &res.filters {
        tbl.add_row([
            f.variable.as_str(),
            f.property.as_str(),
            f.kind.as_str(),
            if f.required { "yes" } else { "no" },
        ]);
    }
    out.push_str(&tbl.render_styled(theme));
}

fn format_pagination_summary(res: &ResourceManifest) -> String {
    format!("{}/max {}", res.items_per_page, res.max_items_per_page)
}

fn format_cache_summary(cache: &CacheManifest) -> String {
    let mut parts = Vec::new();
    if let Some(public) = cache.public {
        parts.push(if public { "public" } else { "private" }.to_owned());
    }
    if let Some(max_age) = cache.max_age {
        parts.push(format!("max-age={max_age}"));
    }
    if let Some(s_maxage) = cache.shared_max_age {
        parts.push(format!("s-maxage={s_maxage}"));
    }
    if cache.etag {
        parts.push("etag".to_owned());
    }
    if parts.is_empty() {
        "configured".to_owned()
    } else {
        parts.join(", ")
    }
}

/// Renders the security configuration and all resource/operation/property security rules styled
/// with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_debug_security_styled(
    manifest: &AppManifest,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    let mut rules: Vec<(&str, String, &str)> = Vec::new();
    for res in &manifest.resources {
        if let Some(expr) = res.security.as_deref() {
            rules.push(("resource", res.short_name.clone(), expr));
        }
        for op in &res.operations {
            if let Some(expr) = op.security.as_deref() {
                rules.push((
                    "operation",
                    format!(
                        "{}::{} ({} {})",
                        res.short_name, op.name, op.method, op.uri_template
                    ),
                    expr,
                ));
            }
            if let Some(expr) = op.security_post_denormalize.as_deref() {
                rules.push((
                    "operation:post_denormalize",
                    format!("{}::{}", res.short_name, op.name),
                    expr,
                ));
            }
        }
        for prop in &res.properties {
            if let Some(expr) = prop.security.as_deref() {
                rules.push((
                    "property",
                    format!("{}.{}", res.short_name, prop.name),
                    expr,
                ));
            }
        }
    }

    if format == OutputFormat::Json {
        let payload = json!({
            "authenticator": manifest.security.authenticator,
            "voters": manifest.security.voters,
            "rules": rules.iter().map(|(scope, target, expr)| json!({
                "scope": scope,
                "target": target,
                "expression": expr,
            })).collect::<Vec<_>>(),
        });
        return Ok(format!("{}\n", serde_json::to_string_pretty(&payload)?));
    }

    let mut sec = KeyValueSection::new("Security");
    sec.add(
        "Authenticator",
        manifest.security.authenticator.as_deref().unwrap_or("none"),
    );
    sec.add(
        "Voters",
        if manifest.security.voters.is_empty() {
            "none".to_owned()
        } else {
            manifest.security.voters.join(", ")
        },
    );

    let mut out = KeyValueSection::render_sections_styled(&[sec], theme);
    push_sub_heading(&mut out, "Security Rules", theme);
    if rules.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let mut tbl = Table::new(["Scope", "Target", "Expression"]);
        for (scope, target, expr) in rules {
            tbl.add_row([theme.accent(scope), target, theme.code(expr)]);
        }
        out.push_str(&tbl.render_styled(theme));
    }
    Ok(out)
}

/// Renders container state registrations, hooks, cache purger, and operation handler bindings
/// styled with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_debug_state_styled(
    manifest: &AppManifest,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    let mut bindings: Vec<(&str, &str, &str, &str, &str)> = Vec::new();
    for res in &manifest.resources {
        for op in &res.operations {
            bindings.push((
                res.short_name.as_str(),
                op.name.as_str(),
                op.method.as_str(),
                op.provider_type.as_deref().unwrap_or("-"),
                op.processor_type.as_deref().unwrap_or("-"),
            ));
        }
    }

    if format == OutputFormat::Json {
        let payload = json!({
            "container": manifest.container,
            "bindings": bindings.iter().map(|(res, op, method, provider, processor)| json!({
                "resource": res,
                "operation": op,
                "method": method,
                "provider": (*provider != "-").then_some(*provider),
                "processor": (*processor != "-").then_some(*processor),
            })).collect::<Vec<_>>(),
        });
        return Ok(format!("{}\n", serde_json::to_string_pretty(&payload)?));
    }

    let mut container = KeyValueSection::new("Container");
    container.add(
        "States",
        if manifest.container.states.is_empty() {
            "none".to_owned()
        } else {
            manifest.container.states.join(", ")
        },
    );
    container.add(
        "Instances",
        if manifest.container.instances.is_empty() {
            "none".to_owned()
        } else {
            manifest.container.instances.join(", ")
        },
    );
    container.add(
        "Lifecycle Hooks",
        if manifest.container.hooks.is_empty() {
            "none".to_owned()
        } else {
            manifest.container.hooks.join(", ")
        },
    );
    container.add(
        "Cache Purger",
        manifest.container.cache_purger.as_deref().unwrap_or("none"),
    );

    let mut out = KeyValueSection::render_sections_styled(&[container], theme);
    push_sub_heading(&mut out, "Operation Handler Bindings", theme);
    if bindings.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let mut tbl = Table::new(["Resource", "Operation", "Method", "Provider", "Processor"]);
        for (res, op, method, provider, processor) in bindings {
            tbl.add_row([
                res.to_owned(),
                op.to_owned(),
                theme.http_method(method),
                provider.to_owned(),
                processor.to_owned(),
            ]);
        }
        out.push_str(&tbl.render_styled(theme));
    }
    Ok(out)
}

/// Exports the OpenAPI 3.1 JSON document to `output` (or returns it directly when `output == "-"`).
///
/// # Errors
///
/// Returns an error if OpenAPI is not enabled on `manifest` or if writing to disk fails.
pub fn export_openapi(manifest: &AppManifest, output: &str, pretty: bool) -> Result<String> {
    let Some(doc) = manifest.openapi.as_ref() else {
        bail!("OpenAPI specification is not available in this application manifest");
    };
    write_or_return_json(doc, output, pretty, "OpenAPI")
}

/// Exports the Hydra `ApiDocumentation` JSON-LD document to `output` (or returns it directly when
/// `output == "-"`).
///
/// # Errors
///
/// Returns an error if Hydra documentation is not available in `manifest` or if writing fails.
pub fn export_hydra(manifest: &AppManifest, output: &str, pretty: bool) -> Result<String> {
    let Some(doc) = manifest.hydra_docs.as_ref() else {
        bail!("Hydra ApiDocumentation is not available in this application manifest");
    };
    write_or_return_json(doc, output, pretty, "Hydra")
}

fn write_or_return_json(doc: &Value, output: &str, pretty: bool, label: &str) -> Result<String> {
    let rendered = if pretty {
        format!("{}\n", serde_json::to_string_pretty(doc)?)
    } else {
        format!("{}\n", serde_json::to_string(doc)?)
    };

    if output == "-" {
        return Ok(rendered);
    }

    let path = Path::new(output);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create `{}`", parent.display()))?;
    }
    fs::write(path, &rendered)
        .with_context(|| format!("failed to write {label} document to `{}`", path.display()))?;
    Ok(format!("Wrote {label} document to `{}`.\n", path.display()))
}

/// Options for `veyrheim cache:purge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachePurgeOptions {
    /// IRIs to purge (e.g. `["/api/books/1", "/api/books"]`).
    pub iris: Vec<String>,
    /// Optional reverse-proxy URL (Varnish / Caddy / Fastly) for direct HTTP `BAN` purging.
    pub url: Option<String>,
    /// HTTP header name carrying the escaped IRI regex on `BAN` requests.
    pub ban_header: String,
    /// Optional Cargo workspace package name override.
    pub package: Option<String>,
    /// Optional Cargo binary target name override.
    pub bin: Option<String>,
}

impl Default for CachePurgeOptions {
    fn default() -> Self {
        Self {
            iris: Vec::new(),
            url: None,
            ban_header: "X-Ban-Url".to_owned(),
            package: None,
            bin: None,
        }
    }
}

/// Purges HTTP cache entries either directly against a reverse-proxy `BAN` endpoint or via the
/// compiled application's `--veyrheim-purge-iris` CLI hook.
///
/// # Errors
///
/// Returns an error if `opts.iris` is empty, if the HTTP `BAN` request fails, or if the project
/// binary hook fails.
pub async fn run_cache_purge(
    project: Option<&ProjectContext>,
    opts: &CachePurgeOptions,
) -> Result<String> {
    if opts.iris.is_empty() {
        bail!("at least one IRI must be provided to `cache:purge`");
    }

    if let Some(proxy_url) = opts.url.as_deref() {
        let pattern = opts
            .iris
            .iter()
            .map(|iri| escape_regex(iri))
            .collect::<Vec<_>>()
            .join("|");
        let ban = Method::from_bytes(b"BAN").context("invalid BAN HTTP method")?;
        let client = reqwest::Client::new();
        let response = client
            .request(ban, proxy_url)
            .header(&opts.ban_header, &pattern)
            .send()
            .await
            .with_context(|| format!("failed to send HTTP BAN to `{proxy_url}`"))?;
        if !response.status().is_success() {
            bail!(
                "HTTP BAN `{proxy_url}` failed with status {}",
                response.status()
            );
        }
        return Ok(format!(
            "Purged {} IRI(s) via BAN `{proxy_url}` ({}: {pattern}).\n",
            opts.iris.len(),
            opts.ban_header
        ));
    }

    let Some(project) = project else {
        bail!("`cache:purge` requires a Veyrheim project or `--url <proxy_url>`");
    };

    let csv = opts.iris.join(",");
    let mut cmd = tokio::process::Command::new("cargo");
    cmd.arg("run").arg("--quiet");
    let manifest_path = project
        .workspace_root
        .as_ref()
        .map_or_else(|| project.manifest_path.clone(), |ws| ws.join("Cargo.toml"));
    cmd.arg("--manifest-path").arg(manifest_path);
    if let Some(pkg) = opts.package.as_deref().or(project.package_name.as_deref()) {
        cmd.arg("--package").arg(pkg);
    }
    if let Some(bin) = opts.bin.as_deref().or(project.bin_name.as_deref()) {
        cmd.arg("--bin").arg(bin);
    }
    cmd.arg("--").arg(PURGE_IRIS_ARG).arg(&csv);

    project.apply_env_to_tokio_command(&mut cmd);
    cmd.env(PURGE_IRIS_ENV_VAR, &csv).env("RUST_LOG", "off");

    let output = cmd
        .output()
        .await
        .context("failed to execute project binary for cache purge")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "cache purge exited with {}: {}",
            output.status,
            stderr.trim()
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if stdout.is_empty() {
        Ok(format!("Purged {} IRI(s).\n", opts.iris.len()))
    } else {
        Ok(format!("{stdout}\n"))
    }
}

fn escape_regex(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Outcome status of a single `veyrheim doctor` check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Check passed without issues.
    Pass,
    /// Check completed with a non-fatal warning.
    Warn,
    /// Check failed and requires attention.
    Fail,
}

impl CheckStatus {
    const fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Warn => "WARN",
            Self::Fail => "FAIL",
        }
    }
}

/// Single diagnostic check entry produced by `veyrheim doctor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorCheck {
    /// Human-readable check name.
    pub name: String,
    /// Check outcome status.
    pub status: CheckStatus,
    /// Diagnostic detail message.
    pub detail: String,
}

/// Renders a `veyrheim doctor` report styled with `theme` (JSON output is never styled) and
/// returns `(output, all_ok)` where `all_ok` is `true` when no check has [`CheckStatus::Fail`].
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_doctor_report_styled(
    checks: &[DoctorCheck],
    format: OutputFormat,
    theme: Theme,
) -> Result<(String, bool)> {
    let all_ok = checks.iter().all(|c| c.status != CheckStatus::Fail);

    if format == OutputFormat::Json {
        let payload = json!({
            "ok": all_ok,
            "checks": checks,
        });
        return Ok((
            format!("{}\n", serde_json::to_string_pretty(&payload)?),
            all_ok,
        ));
    }

    let mut table = Table::new(["Status", "Check", "Detail"]);
    for check in checks {
        let badge = if theme.is_enabled() {
            let glyph = match check.status {
                CheckStatus::Pass => theme.success_bold("✓"),
                CheckStatus::Warn => theme.warning_bold("!"),
                CheckStatus::Fail => theme.error_bold("✗"),
            };
            format!("{glyph} {}", theme.status_badge(check.status.label()))
        } else {
            check.status.label().to_owned()
        };
        table.add_row([badge, check.name.clone(), check.detail.clone()]);
    }
    let mut out = table.render_styled(theme);
    let passed = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Pass)
        .count();
    let warned = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Warn)
        .count();
    let failed = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail)
        .count();
    let summary_text = format!("Summary: {passed} passed, {warned} warning(s), {failed} failed");
    if theme.is_enabled() {
        let console = Console::new(theme, false);
        out.push('\n');
        if failed > 0 {
            out.push_str(&console.render_error(&summary_text));
        } else if warned > 0 {
            out.push_str(&console.render_warning(&summary_text));
        } else {
            out.push_str(&console.render_success(&summary_text));
        }
    } else {
        let _ = writeln!(out, "\n{summary_text}");
    }
    Ok((out, all_ok))
}

/// Builds the full list of diagnostic checks for `veyrheim doctor`.
#[must_use]
pub fn build_doctor_checks(
    project: Option<&ProjectContext>,
    inspect_res: Option<Result<&InspectResult, String>>,
    db_check: Option<Result<String, String>>,
    migration_check: Option<Result<String, String>>,
) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    let tc = ToolchainInfo::detect();

    checks.push(DoctorCheck {
        name: "Rust toolchain".to_owned(),
        status: if tc.rustc_version != "unknown" && tc.cargo_version != "unknown" {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: format!("{} / {}", tc.rustc_version, tc.cargo_version),
    });

    push_project_checks(project, &mut checks);

    if let Some(res) = inspect_res {
        match res {
            Ok(inspected) => {
                let status = if inspected.manifest.source == ManifestSource::AppHook {
                    CheckStatus::Pass
                } else {
                    CheckStatus::Warn
                };
                checks.push(DoctorCheck {
                    name: "App introspection".to_owned(),
                    status,
                    detail: format!(
                        "{} ({} resources, {} routes)",
                        inspected.manifest.source,
                        inspected.manifest.resources.len(),
                        inspected.manifest.routes.len()
                    ),
                });
            }
            Err(err) => {
                checks.push(DoctorCheck {
                    name: "App introspection".to_owned(),
                    status: CheckStatus::Fail,
                    detail: err,
                });
            }
        }
    }

    if let Some(db) = db_check {
        match db {
            Ok(msg) => checks.push(DoctorCheck {
                name: "Database connectivity".to_owned(),
                status: CheckStatus::Pass,
                detail: msg,
            }),
            Err(err) => checks.push(DoctorCheck {
                name: "Database connectivity".to_owned(),
                status: CheckStatus::Fail,
                detail: err,
            }),
        }
    }

    if let Some(mig) = migration_check {
        match mig {
            Ok(msg) => checks.push(DoctorCheck {
                name: "Migrations status".to_owned(),
                status: CheckStatus::Pass,
                detail: msg,
            }),
            Err(err) => checks.push(DoctorCheck {
                name: "Migrations status".to_owned(),
                status: CheckStatus::Warn,
                detail: err,
            }),
        }
    }

    checks
}

fn push_project_checks(project: Option<&ProjectContext>, checks: &mut Vec<DoctorCheck>) {
    let Some(proj) = project else {
        checks.push(DoctorCheck {
            name: "Cargo project".to_owned(),
            status: CheckStatus::Fail,
            detail: "no Cargo.toml found in current or parent directories".to_owned(),
        });
        return;
    };

    checks.push(DoctorCheck {
        name: "Cargo project".to_owned(),
        status: CheckStatus::Pass,
        detail: format!(
            "{} ({})",
            proj.package_name.as_deref().unwrap_or("workspace"),
            proj.root.display()
        ),
    });

    checks.push(DoctorCheck {
        name: "Veyrheim dependency".to_owned(),
        status: if proj.veyrheim_version.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: proj.veyrheim_version.as_deref().map_or_else(
            || "not found in Cargo.toml [dependencies]".to_owned(),
            |v| {
                if proj.veyrheim_features.is_empty() {
                    format!("veyrheim {v}")
                } else {
                    format!("veyrheim {v} [{}]", proj.veyrheim_features.join(", "))
                }
            },
        ),
    });

    checks.push(DoctorCheck {
        name: "Environment (.env)".to_owned(),
        status: if proj.env_files_loaded.is_empty() {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail: if proj.env_files_loaded.is_empty() {
            "no .env or .env.local files found".to_owned()
        } else {
            format!("loaded {} file(s)", proj.env_files_loaded.len())
        },
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use veyrheim::core::{
        ContainerManifest, EndpointsManifest, FilterManifest, MANIFEST_SCHEMA_VERSION,
        OperationManifest, PropertyManifest, SecurityManifest,
    };

    use super::*;

    #[allow(clippy::too_many_lines)]
    fn sample_manifest() -> AppManifest {
        AppManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            source: ManifestSource::AppHook,
            veyrheim_version: "0.1.0".to_owned(),
            title: "Bookstore API".to_owned(),
            version: "1.0.0".to_owned(),
            description: Some("Demo catalog".to_owned()),
            context_mode: "external".to_owned(),
            allow_json_media_type_alias: true,
            default_cache_headers: None,
            endpoints: EndpointsManifest {
                api_prefix: String::new(),
                entrypoint: Some("/".to_owned()),
                hydra_docs: "/docs.jsonld".to_owned(),
                openapi_spec: Some("/docs.json".to_owned()),
                swagger_ui: Some("/docs".to_owned()),
                redoc: None,
                scalar: None,
            },
            security: SecurityManifest {
                authenticator: Some("JwtAuthenticator".to_owned()),
                voters: vec!["BookOwnerVoter".to_owned()],
            },
            container: ContainerManifest {
                states: vec!["DatabaseConnection".to_owned()],
                instances: vec!["BookProvider".to_owned()],
                hooks: vec!["AuditLogHook".to_owned()],
                cache_purger: Some("VarnishPurger".to_owned()),
            },
            resources: vec![ResourceManifest {
                short_name: "Book".to_owned(),
                rust_type_name: "bookstore::Book".to_owned(),
                base_path: "/api/books".to_owned(),
                jsonld_types: vec!["https://schema.org/Book".to_owned()],
                description: Some("A published book".to_owned()),
                properties: vec![
                    PropertyManifest {
                        name: "id".to_owned(),
                        serialized_name: "id".to_owned(),
                        rust_type: "Uuid".to_owned(),
                        property_type: "uuid".to_owned(),
                        iri: None,
                        readable: true,
                        writable: false,
                        identifier: true,
                        required: false,
                        nullable: false,
                        sortable: false,
                        relation: None,
                        read_groups: Vec::new(),
                        write_groups: Vec::new(),
                        security: None,
                    },
                    PropertyManifest {
                        name: "secret_notes".to_owned(),
                        serialized_name: "secret_notes".to_owned(),
                        rust_type: "Option<String>".to_owned(),
                        property_type: "string".to_owned(),
                        iri: None,
                        readable: true,
                        writable: true,
                        identifier: false,
                        required: false,
                        nullable: true,
                        sortable: false,
                        relation: None,
                        read_groups: Vec::new(),
                        write_groups: Vec::new(),
                        security: Some("is_granted('ROLE_ADMIN')".to_owned()),
                    },
                ],
                operations: vec![
                    OperationManifest {
                        name: "book_get_collection".to_owned(),
                        kind: "get_collection".to_owned(),
                        method: "GET".to_owned(),
                        uri_template: "/api/books".to_owned(),
                        status_code: 200,
                        provider_type: Some("BookCollectionProvider".to_owned()),
                        processor_type: None,
                        summary: Some("List books".to_owned()),
                        deprecated: false,
                        deprecation_reason: None,
                        sunset: None,
                        is_subresource: false,
                        messenger: false,
                        security: None,
                        security_post_denormalize: None,
                        cache_headers: None,
                    },
                    OperationManifest {
                        name: "book_get".to_owned(),
                        kind: "get".to_owned(),
                        method: "GET".to_owned(),
                        uri_template: "/api/books/{id}".to_owned(),
                        status_code: 200,
                        provider_type: Some("BookProvider".to_owned()),
                        processor_type: None,
                        summary: None,
                        deprecated: true,
                        deprecation_reason: None,
                        sunset: None,
                        is_subresource: false,
                        messenger: false,
                        security: Some("is_granted('BOOK_VIEW', object)".to_owned()),
                        security_post_denormalize: None,
                        cache_headers: None,
                    },
                    OperationManifest {
                        name: "book_featured".to_owned(),
                        kind: "custom".to_owned(),
                        method: "GET".to_owned(),
                        uri_template: "/api/books/featured".to_owned(),
                        status_code: 200,
                        provider_type: Some("FeaturedBooksProvider".to_owned()),
                        processor_type: None,
                        summary: None,
                        deprecated: false,
                        deprecation_reason: None,
                        sunset: None,
                        is_subresource: false,
                        messenger: false,
                        security: None,
                        security_post_denormalize: None,
                        cache_headers: None,
                    },
                    OperationManifest {
                        name: "book_post".to_owned(),
                        kind: "post".to_owned(),
                        method: "POST".to_owned(),
                        uri_template: "/api/books".to_owned(),
                        status_code: 201,
                        provider_type: None,
                        processor_type: Some("CreateBookProcessor".to_owned()),
                        summary: None,
                        deprecated: false,
                        deprecation_reason: None,
                        sunset: None,
                        is_subresource: false,
                        messenger: false,
                        security: Some("is_granted('ROLE_EDITOR')".to_owned()),
                        security_post_denormalize: None,
                        cache_headers: None,
                    },
                ],
                filters: vec![FilterManifest {
                    variable: "title".to_owned(),
                    property: "title".to_owned(),
                    kind: "search".to_owned(),
                    required: false,
                }],
                default_order: Vec::new(),
                property_filter_enabled: true,
                max_depth: None,
                items_per_page: 30,
                max_items_per_page: 100,
                client_items_per_page: true,
                cursor_pagination: false,
                security: Some("is_granted('PUBLIC_ACCESS')".to_owned()),
                cache_headers: Some(CacheManifest {
                    max_age: Some(60),
                    shared_max_age: Some(300),
                    stale_while_revalidate: None,
                    stale_if_error: None,
                    public: Some(true),
                    vary: vec!["Accept".to_owned()],
                    etag: true,
                }),
            }],
            routes: vec![
                RouteManifest {
                    method: "GET".to_owned(),
                    path: "/api/books".to_owned(),
                    name: "book_get_collection".to_owned(),
                    kind: RouteKind::ResourceOperation,
                    resource: Some("Book".to_owned()),
                    handler: Some("BookCollectionProvider".to_owned()),
                    security: None,
                    deprecated: false,
                    status_code: 200,
                    summary: Some("List books".to_owned()),
                },
                RouteManifest {
                    method: "POST".to_owned(),
                    path: "/api/books".to_owned(),
                    name: "book_post".to_owned(),
                    kind: RouteKind::ResourceOperation,
                    resource: Some("Book".to_owned()),
                    handler: Some("CreateBookProcessor".to_owned()),
                    security: Some("is_granted('ROLE_EDITOR')".to_owned()),
                    deprecated: false,
                    status_code: 201,
                    summary: None,
                },
                RouteManifest {
                    method: "GET".to_owned(),
                    path: "/api/books/{id}".to_owned(),
                    name: "book_get".to_owned(),
                    kind: RouteKind::ResourceOperation,
                    resource: Some("Book".to_owned()),
                    handler: Some("BookProvider".to_owned()),
                    security: Some("is_granted('BOOK_VIEW', object)".to_owned()),
                    deprecated: true,
                    status_code: 200,
                    summary: None,
                },
                RouteManifest {
                    method: "GET".to_owned(),
                    path: "/api/books/featured".to_owned(),
                    name: "book_featured".to_owned(),
                    kind: RouteKind::CustomOperation,
                    resource: Some("Book".to_owned()),
                    handler: Some("FeaturedBooksProvider".to_owned()),
                    security: None,
                    deprecated: false,
                    status_code: 200,
                    summary: None,
                },
                RouteManifest {
                    method: "GET".to_owned(),
                    path: "/docs.json".to_owned(),
                    name: "openapi_spec".to_owned(),
                    kind: RouteKind::OpenApiSpec,
                    resource: None,
                    handler: None,
                    security: None,
                    deprecated: false,
                    status_code: 200,
                    summary: None,
                },
            ],
            hydra_docs: Some(json!({ "@type": "hydra:ApiDocumentation" })),
            openapi: Some(json!({ "openapi": "3.1.0", "info": { "title": "Bookstore API" } })),
        }
    }

    #[test]
    fn lists_all_command_groups() {
        let out = run_list_styled(Theme::plain());
        assert!(out.contains("Veyrheim CLI"));
        assert!(out.contains("Lifecycle"));
        assert!(out.contains("Inspection & Debug"));
        assert!(out.contains("Make (Code Generation)"));
        assert!(out.contains("make:resource"));
        assert!(out.contains("route:match"));
    }

    #[test]
    fn renders_about_in_table_and_json() {
        let manifest = sample_manifest();
        let table = render_about_styled(
            None,
            Some(&manifest),
            &["static fallback".to_owned()],
            Some("postgres://***@localhost/app"),
            OutputFormat::Table,
            Theme::plain(),
        )
        .unwrap();
        assert!(table.contains("Bookstore API"));
        assert!(table.contains("JwtAuthenticator"));
        assert!(table.contains("static fallback"));

        let json_out = render_about_styled(
            None,
            Some(&manifest),
            &[],
            None,
            OutputFormat::Json,
            Theme::plain(),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed["api"]["title"], "Bookstore API");
    }

    #[test]
    fn filters_route_list_and_marks_deprecated() {
        let manifest = sample_manifest();
        let all = render_route_list_styled(
            &manifest,
            &RouteListFilter::default(),
            OutputFormat::Table,
            Theme::plain(),
        )
        .unwrap();
        assert!(all.contains("/docs.json"));
        assert!(all.contains("book_get [deprecated]"));

        let api_only = render_route_list_styled(
            &manifest,
            &RouteListFilter {
                include_framework: false,
                method: Some("GET".to_owned()),
                ..RouteListFilter::default()
            },
            OutputFormat::Table,
            Theme::plain(),
        )
        .unwrap();
        assert!(!api_only.contains("/docs.json"));
        assert!(!api_only.contains("POST"));
        assert!(api_only.contains("/api/books/{id}"));
    }

    #[test]
    fn matches_routes_preferring_static_over_param_and_reports_405() {
        let manifest = sample_manifest();

        let static_hit = match_route(&manifest, "GET", "/api/books/featured?page=2");
        assert!(static_hit.matched);
        assert_eq!(static_hit.route.as_ref().unwrap().name, "book_featured");
        assert_eq!(static_hit.path_params, Vec::<(String, String)>::new());

        let param_hit = match_route(&manifest, "get", "/api/books/42");
        assert!(param_hit.matched);
        assert_eq!(param_hit.route.as_ref().unwrap().name, "book_get");
        assert_eq!(
            param_hit.path_params,
            vec![("id".to_owned(), "42".to_owned())]
        );
        let rendered_hit =
            render_route_match_styled(&param_hit, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(rendered_hit.contains("Matched Route"));
        assert!(rendered_hit.contains("42"));

        let wrong_method = match_route(&manifest, "DELETE", "/api/books");
        assert!(!wrong_method.matched);
        assert_eq!(wrong_method.allowed_methods, vec!["GET", "POST"]);
        let rendered_miss =
            render_route_match_styled(&wrong_method, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(rendered_miss.contains("405 Method Not Allowed — allowed: GET, POST"));
    }

    #[test]
    fn renders_debug_resource_list_and_detail() {
        let manifest = sample_manifest();
        let list =
            render_debug_resource_styled(&manifest, None, OutputFormat::Table, Theme::plain())
                .unwrap();
        assert!(list.contains("Book"));
        assert!(list.contains("/api/books"));
        assert!(list.contains("max-age=60"));

        let detail = render_debug_resource_styled(
            &manifest,
            Some("book"),
            OutputFormat::Table,
            Theme::plain(),
        )
        .unwrap();
        assert!(detail.contains("Resource: Book"));
        assert!(detail.contains("secret_notes"));
        assert!(detail.contains("CreateBookProcessor"));
        assert!(detail.contains("title"));

        let err = render_debug_resource_styled(
            &manifest,
            Some("Unknown"),
            OutputFormat::Table,
            Theme::plain(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("available: Book"));
    }

    #[test]
    fn renders_debug_security_and_state() {
        let manifest = sample_manifest();
        let sec =
            render_debug_security_styled(&manifest, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(sec.contains("JwtAuthenticator"));
        assert!(sec.contains("BookOwnerVoter"));
        assert!(sec.contains("Book.secret_notes"));
        assert!(sec.contains("ROLE_ADMIN"));

        let state =
            render_debug_state_styled(&manifest, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(state.contains("DatabaseConnection"));
        assert!(state.contains("AuditLogHook"));
        assert!(state.contains("VarnishPurger"));
        assert!(state.contains("CreateBookProcessor"));
    }

    #[test]
    fn exports_openapi_and_hydra_to_stdout() {
        let manifest = sample_manifest();
        let openapi = export_openapi(&manifest, "-", true).unwrap();
        assert!(openapi.contains("\"openapi\": \"3.1.0\""));

        let hydra = export_hydra(&manifest, "-", false).unwrap();
        assert!(hydra.contains("hydra:ApiDocumentation"));
    }

    #[test]
    fn renders_doctor_report_and_computes_overall_status() {
        let passing = vec![
            DoctorCheck {
                name: "Rust toolchain".to_owned(),
                status: CheckStatus::Pass,
                detail: "rustc 1.94.0".to_owned(),
            },
            DoctorCheck {
                name: "Env".to_owned(),
                status: CheckStatus::Warn,
                detail: "no .env".to_owned(),
            },
        ];
        let (out, ok) =
            render_doctor_report_styled(&passing, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(ok);
        assert!(out.contains("1 passed, 1 warning(s), 0 failed"));

        let failing = vec![DoctorCheck {
            name: "Database".to_owned(),
            status: CheckStatus::Fail,
            detail: "connection refused".to_owned(),
        }];
        let (_, ok_fail) =
            render_doctor_report_styled(&failing, OutputFormat::Json, Theme::plain()).unwrap();
        assert!(!ok_fail);
    }

    #[test]
    fn styled_inspect_renderers_emit_ansi_only_when_colored_and_never_for_json() {
        let manifest = sample_manifest();
        let colored = Theme::colored();
        let plain = Theme::plain();

        // list
        let list_colored = run_list_styled(colored);
        assert!(list_colored.contains('\x1b'));
        assert!(list_colored.contains("Tip:"));
        assert!(!run_list_styled(plain).contains('\x1b'));

        // about
        let about_colored = render_about_styled(
            None,
            Some(&manifest),
            &[],
            None,
            OutputFormat::Table,
            colored,
        )
        .unwrap();
        assert!(about_colored.contains('\x1b'));
        assert!(about_colored.contains("Bookstore API"));
        let about_json = render_about_styled(
            None,
            Some(&manifest),
            &[],
            None,
            OutputFormat::Json,
            colored,
        )
        .unwrap();
        assert!(!about_json.contains('\x1b'));
        assert!(serde_json::from_str::<Value>(&about_json).is_ok());

        // route:list
        let routes_colored = render_route_list_styled(
            &manifest,
            &RouteListFilter::default(),
            OutputFormat::Table,
            colored,
        )
        .unwrap();
        assert!(routes_colored.contains('\x1b'));
        assert!(routes_colored.contains("Showing 5 route(s)"));
        let routes_json = render_route_list_styled(
            &manifest,
            &RouteListFilter::default(),
            OutputFormat::Json,
            colored,
        )
        .unwrap();
        assert!(!routes_json.contains('\x1b'));

        // route:match
        let matched = match_route(&manifest, "GET", "/api/books/42");
        let match_colored =
            render_route_match_styled(&matched, OutputFormat::Table, colored).unwrap();
        assert!(match_colored.contains('\x1b'));
        let match_json = render_route_match_styled(&matched, OutputFormat::Json, colored).unwrap();
        assert!(!match_json.contains('\x1b'));

        // debug:resource (summary + detail)
        let res_colored =
            render_debug_resource_styled(&manifest, None, OutputFormat::Table, colored).unwrap();
        assert!(res_colored.contains('\x1b'));
        let res_detail_colored =
            render_debug_resource_styled(&manifest, Some("Book"), OutputFormat::Table, colored)
                .unwrap();
        assert!(res_detail_colored.contains('\x1b'));
        let res_json =
            render_debug_resource_styled(&manifest, Some("Book"), OutputFormat::Json, colored)
                .unwrap();
        assert!(!res_json.contains('\x1b'));

        // debug:security & debug:state
        let sec_colored =
            render_debug_security_styled(&manifest, OutputFormat::Table, colored).unwrap();
        assert!(sec_colored.contains('\x1b'));
        assert!(
            !render_debug_security_styled(&manifest, OutputFormat::Json, colored)
                .unwrap()
                .contains('\x1b')
        );

        let state_colored =
            render_debug_state_styled(&manifest, OutputFormat::Table, colored).unwrap();
        assert!(state_colored.contains('\x1b'));
        assert!(
            !render_debug_state_styled(&manifest, OutputFormat::Json, colored)
                .unwrap()
                .contains('\x1b')
        );

        // doctor
        let checks = vec![
            DoctorCheck {
                name: "Toolchain".to_owned(),
                status: CheckStatus::Pass,
                detail: "ok".to_owned(),
            },
            DoctorCheck {
                name: "Env".to_owned(),
                status: CheckStatus::Warn,
                detail: "missing .env".to_owned(),
            },
        ];
        let (doc_colored, ok) =
            render_doctor_report_styled(&checks, OutputFormat::Table, colored).unwrap();
        assert!(ok);
        assert!(doc_colored.contains('\x1b'));
        assert!(doc_colored.contains("✓"));
        let (doc_json, _) =
            render_doctor_report_styled(&checks, OutputFormat::Json, colored).unwrap();
        assert!(!doc_json.contains('\x1b'));
    }

    #[tokio::test]
    async fn run_cache_purge_sends_escaped_ban_and_handles_errors() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let empty_err = run_cache_purge(None, &CachePurgeOptions::default())
            .await
            .expect_err("empty iris must error");
        assert!(empty_err.to_string().contains("at least one IRI"));

        let missing_project_err = run_cache_purge(
            None,
            &CachePurgeOptions {
                iris: vec!["/api/books/1".to_owned()],
                ..CachePurgeOptions::default()
            },
        )
        .await
        .expect_err("missing project and url must error");
        assert!(missing_project_err.to_string().contains("requires"));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for status in ["200 OK", "502 Bad Gateway"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap();
                captured.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
                stream.write_all(resp.as_bytes()).await.unwrap();
            }
            captured
        });

        let ok_msg = run_cache_purge(
            None,
            &CachePurgeOptions {
                iris: vec![
                    "/api/books?page=1".to_owned(),
                    "/api/books/1.json".to_owned(),
                ],
                url: Some(format!("http://{addr}")),
                ban_header: "X-Custom-Ban".to_owned(),
                ..CachePurgeOptions::default()
            },
        )
        .await
        .unwrap();
        assert!(ok_msg.contains("Purged 2 IRI(s)"));
        assert!(ok_msg.contains("X-Custom-Ban"));

        let err_502 = run_cache_purge(
            None,
            &CachePurgeOptions {
                iris: vec!["/api/books".to_owned()],
                url: Some(format!("http://{addr}")),
                ..CachePurgeOptions::default()
            },
        )
        .await
        .expect_err("502 must fail");
        assert!(err_502.to_string().contains("502"));

        let requests = server.await.unwrap();
        assert!(requests[0].starts_with("BAN / HTTP/1.1"));
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("x-custom-ban: /api/books\\?page=1|/api/books/1\\.json"),
            "unexpected BAN request:\n{}",
            requests[0]
        );
    }
}

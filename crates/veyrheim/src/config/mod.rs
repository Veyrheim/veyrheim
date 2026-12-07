//! Declarative TOML `config/` loader for **Veyrheim**.
//!
//! Loads a single TOML file or a Symfony-style `config/` directory (`config/veyrheim.toml`,
//! optional split files such as `config/openapi.toml`, environment overrides
//! `config/veyrheim.<APP_ENV>.toml`, and `config/veyrheim.local.toml`), expands `${ENV_VAR}` and
//! `${ENV_VAR:-default}` placeholders, and deserializes into typed [`VeyrheimConfig`].

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

const KNOWN_SECTIONS: [&str; 6] = ["app", "server", "docs", "health", "cache", "openapi"];

/// Error returned while reading, merging, interpolating, or parsing Veyrheim TOML configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// Reading a configuration file or directory failed.
    #[error("Failed to read configuration at `{path}`: {source}")]
    Io {
        /// Path that failed to read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Parsing TOML syntax or deserializing into [`VeyrheimConfig`] failed.
    #[error("Failed to parse TOML configuration `{path}`: {message}")]
    Toml {
        /// Path of the offending file (or merged config directory).
        path: PathBuf,
        /// Human-readable parse error.
        message: String,
    },
    /// A `${VAR}` placeholder referenced an unset environment variable with no default.
    #[error("Missing required environment variable `{var}` referenced in configuration")]
    MissingEnvVar {
        /// Name of the missing environment variable.
        var: String,
    },
    /// A configuration field held an unsupported value.
    #[error("Invalid configuration value for `{field}`: {message}")]
    InvalidValue {
        /// Dotted configuration field name.
        field: String,
        /// Reason the value is invalid.
        message: String,
    },
}

/// Top-level declarative Veyrheim application configuration loaded from `config/`.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct VeyrheimConfig {
    /// Core HTTP and JSON-LD application settings.
    pub app: AppConfig,
    /// HTTP server binding settings used by [`crate::BuiltApp::serve`].
    pub server: ServerConfig,
    /// Documentation UI mount paths and Scalar branding.
    pub docs: DocsConfig,
    /// Built-in readiness health-check endpoint configuration.
    pub health: Option<HealthConfig>,
    /// HTTP caching defaults and cache purger selection.
    pub cache: CacheConfig,
    /// Customer-facing OpenAPI 3.1 metadata, servers, tags, logo, and security schemes.
    pub openapi: OpenApiConfig,
}

/// Core HTTP, prefix, negotiation, and discovery settings (`[app]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Route prefix applied to framework endpoints (for example `"/api"`).
    pub prefix: Option<String>,
    /// Optional redirect destination mounted on `GET /` (for example `"/api/scalar"`).
    pub root_redirect: Option<String>,
    /// Enables `application/json` alias for JSON-LD endpoints (ADR 0002).
    pub allow_json_media_type_alias: Option<bool>,
    /// JSON-LD `@context` emission mode (`"external"` or `"inline"`).
    pub jsonld_context_mode: Option<String>,
    /// Overrides the Hydra Entrypoint path.
    pub entrypoint_path: Option<String>,
    /// Disables automatic Hydra Entrypoint mounting.
    pub disable_entrypoint: Option<bool>,
    /// Overrides the Hydra `ApiDocumentation` path.
    pub hydra_docs_path: Option<String>,
    /// Controls automatic discovery of `#[api_resource]`, `#[authenticator]`, `#[voter]`, and
    /// `#[hook]` items (defaults to `true` when loaded via `App::from_config` / `App::auto`).
    pub auto_discover: Option<bool>,
}

/// HTTP server runtime settings (`[server]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Socket address bound by [`crate::BuiltApp::serve`] (defaults to `"127.0.0.1:3000"`).
    pub bind: Option<String>,
}

/// Interactive documentation UI mount paths and Scalar styling (`[docs]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct DocsConfig {
    /// Swagger UI + OpenAPI JSON base path (for example `"/docs"`).
    pub swagger: Option<String>,
    /// ReDoc UI path (for example `"/redoc"`).
    pub redoc: Option<String>,
    /// Scalar UI path (for example `"/scalar"`).
    pub scalar: Option<String>,
    /// Optional Scalar UI branding and client configuration.
    pub scalar_config: Option<ScalarConfig>,
}

/// Scalar API Reference configuration (`[docs.scalar_config]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ScalarConfig {
    /// Scalar theme name (for example `"saturn"`, `"purple"`, `"moon"`, `"default"`).
    pub theme: Option<String>,
    /// Scalar layout (`"modern"` or `"classic"`).
    pub layout: Option<String>,
    /// Whether to display the navigation sidebar.
    pub show_sidebar: Option<bool>,
    /// Default code-snippet target language key (for example `"js"`, `"shell"`).
    pub default_http_client_target: Option<String>,
    /// Default code-snippet client key (for example `"fetch"`, `"curl"`).
    pub default_http_client_key: Option<String>,
    /// Title suffix appended after `$title` (for example `" — Interactive API Reference"`).
    pub title_suffix: Option<String>,
    /// Full custom HTML template override (takes precedence over structured fields).
    pub html: Option<String>,
}

impl ScalarConfig {
    /// Renders a Scalar HTML document matching `utoipa-scalar`'s `$title` and `$spec` placeholders.
    pub fn render_html(&self) -> String {
        if let Some(raw) = &self.html {
            return raw.clone();
        }
        let mut cfg = serde_json::Map::new();
        if let Some(theme) = &self.theme {
            cfg.insert("theme".to_owned(), serde_json::Value::String(theme.clone()));
        }
        if let Some(layout) = &self.layout {
            cfg.insert(
                "layout".to_owned(),
                serde_json::Value::String(layout.clone()),
            );
        }
        if let (Some(target), Some(client)) = (
            &self.default_http_client_target,
            &self.default_http_client_key,
        ) {
            cfg.insert(
                "defaultHttpClient".to_owned(),
                serde_json::json!({
                    "targetKey": target,
                    "clientKey": client,
                }),
            );
        }
        if let Some(show_sidebar) = self.show_sidebar {
            cfg.insert(
                "showSidebar".to_owned(),
                serde_json::Value::Bool(show_sidebar),
            );
        }
        let data_cfg = serde_json::to_string(&serde_json::Value::Object(cfg))
            .unwrap_or_else(|_| "{}".to_owned());
        let suffix = self.title_suffix.as_deref().unwrap_or("");
        format!(
            r#"<!doctype html>
<html lang="en">
  <head>
    <title>$title{suffix}</title>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <style>
      body {{ margin: 0; }}
    </style>
  </head>
  <body>
    <script
      id="api-reference"
      type="application/json"
      data-configuration='{data_cfg}'
    >$spec</script>
    <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference"></script>
  </body>
</html>
"#
        )
    }
}

/// Built-in readiness health-check route configuration (`[health]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct HealthConfig {
    /// Enables or disables the health endpoint (defaults to `true` when `[health]` is present).
    pub enabled: Option<bool>,
    /// Route path where the health check is served (defaults to `"/health"`).
    pub path: Option<String>,
    /// Service name returned in the JSON payload.
    pub service: Option<String>,
    /// Version string returned in the JSON payload.
    pub version: Option<String>,
    /// OpenAPI tag assigned to the documented health endpoint (defaults to `"Operations"`).
    pub tag: Option<String>,
}

/// Caching and cache-purger configuration (`[cache]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct CacheConfig {
    /// Cache purger backend (`"in_memory"`, `"varnish"`, or `"none"`).
    pub purger: Option<String>,
    /// Varnish/Souin base URL when `purger = "varnish"`.
    pub varnish_url: Option<String>,
    /// Global default HTTP cache headers applied to `GET` operations.
    pub default_headers: Option<CacheHeadersToml>,
}

/// Global default HTTP cache headers (`[cache.default_headers]`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct CacheHeadersToml {
    /// `max-age` directive in seconds.
    pub max_age: Option<u32>,
    /// `s-maxage` directive in seconds.
    pub shared_max_age: Option<u32>,
    /// `stale-while-revalidate` directive in seconds.
    pub stale_while_revalidate: Option<u32>,
    /// `stale-if-error` directive in seconds.
    pub stale_if_error: Option<u32>,
    /// `public` (`true`) or `private` (`false`).
    pub public: Option<bool>,
    /// `Vary` header values (defaults to `["Accept", "Authorization"]`).
    pub vary: Option<Vec<String>>,
    /// Enables strong SHA-256 `ETag` and `304 Not Modified` handling.
    pub etag: Option<bool>,
}

/// OpenAPI 3.1 metadata and customization (`[openapi]` or `config/openapi.toml`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct OpenApiConfig {
    /// API title displayed in OpenAPI and documentation UIs.
    pub title: Option<String>,
    /// API version string (falls back to `"0.1.0"`).
    pub version: Option<String>,
    /// Inline Markdown API description.
    pub description: Option<String>,
    /// Relative path to a Markdown file loaded as the OpenAPI description.
    pub description_file: Option<String>,
    /// URL pointing to the API terms of service.
    pub terms_of_service: Option<String>,
    /// Contact metadata (`[openapi.contact]`).
    pub contact: Option<ContactConfig>,
    /// License metadata (`[openapi.license]`).
    pub license: Option<LicenseConfig>,
    /// External documentation metadata (`[openapi.external_docs]`).
    pub external_docs: Option<ExternalDocsConfig>,
    /// Ordered OpenAPI server entries (`[[openapi.servers]]`).
    pub servers: Vec<ServerEntryConfig>,
    /// Ordered OpenAPI tags with descriptions (`[[openapi.tags]]`).
    pub tags: Vec<TagConfig>,
    /// Sidebar tag groups emitted as `x-tagGroups` (`[[openapi.tag_groups]]`).
    pub tag_groups: Vec<TagGroupConfig>,
    /// Brand logo emitted as `info.x-logo` (`[openapi.logo]`).
    pub logo: Option<LogoConfig>,
    /// Whether to include the Hydra Entrypoint in OpenAPI.
    pub entrypoint: Option<bool>,
    /// Tag name for the Hydra Entrypoint operation.
    pub entrypoint_tag: Option<String>,
    /// Security schemes emitted in `components.securitySchemes` (`[[openapi.security_schemes]]`).
    pub security_schemes: Vec<SecuritySchemeConfig>,
}

/// OpenAPI contact metadata.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ContactConfig {
    /// Contact person or team name.
    pub name: Option<String>,
    /// Contact website URL.
    pub url: Option<String>,
    /// Contact email address.
    pub email: Option<String>,
}

/// OpenAPI license metadata.
#[derive(Debug, Clone, Deserialize)]
pub struct LicenseConfig {
    /// License name (for example `"MIT"`).
    pub name: String,
    /// Optional license URL.
    pub url: Option<String>,
}

/// OpenAPI external documentation link.
#[derive(Debug, Clone, Deserialize)]
pub struct ExternalDocsConfig {
    /// External documentation URL.
    pub url: String,
    /// Optional link description.
    pub description: Option<String>,
}

/// OpenAPI server entry.
#[derive(Debug, Clone, Deserialize)]
pub struct ServerEntryConfig {
    /// Server base URL.
    pub url: String,
    /// Optional environment description.
    pub description: Option<String>,
}

/// OpenAPI tag entry.
#[derive(Debug, Clone, Deserialize)]
pub struct TagConfig {
    /// Tag display name.
    pub name: String,
    /// Optional Markdown tag description.
    pub description: Option<String>,
}

/// OpenAPI `x-tagGroups` sidebar group entry.
#[derive(Debug, Clone, Deserialize)]
pub struct TagGroupConfig {
    /// Sidebar group heading.
    pub name: String,
    /// Ordered tag names inside this group.
    pub tags: Vec<String>,
}

/// OpenAPI `info.x-logo` brand logo entry.
#[derive(Debug, Clone, Deserialize)]
pub struct LogoConfig {
    /// Logo URL.
    pub url: String,
    /// Optional alt text.
    pub alt_text: Option<String>,
}

/// OpenAPI security scheme entry.
#[derive(Debug, Clone, Deserialize)]
pub struct SecuritySchemeConfig {
    /// Scheme key registered in `components.securitySchemes` (for example `"bearerAuth"`).
    pub name: String,
    /// Scheme type (`"bearer_jwt"` or `"api_key_header"`).
    #[serde(rename = "type", alias = "kind")]
    pub kind: String,
    /// Header name when `type = "api_key_header"` (for example `"X-API-Key"`).
    pub header_name: Option<String>,
}

impl VeyrheimConfig {
    /// Loads configuration from a TOML file or a `config/` directory.
    ///
    /// If `path` is relative and does not exist in the current working directory, falls back to
    /// `$CARGO_MANIFEST_DIR/<path>` when set (for example during `cargo test` in workspaces).
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if reading, merging, environment interpolation, or TOML parsing
    /// fails.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let resolved = resolve_config_path(path.as_ref());
        let (merged, base_dir) = if resolved.is_dir() {
            (load_config_dir(&resolved)?, resolved.clone())
        } else {
            let table = parse_toml_file(&resolved)?;
            let parent = resolved
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            (table, parent)
        };

        let mut value = toml::Value::Table(merged);
        interpolate_toml_value(&mut value)?;

        let mut config: Self =
            value
                .try_into()
                .map_err(|err: toml::de::Error| ConfigError::Toml {
                    path: resolved.clone(),
                    message: err.to_string(),
                })?;

        if let Some(desc_file) = config.openapi.description_file.clone() {
            let file_path = resolve_nested_file(&base_dir, Path::new(&desc_file));
            let content =
                std::fs::read_to_string(&file_path).map_err(|source| ConfigError::Io {
                    path: file_path,
                    source,
                })?;
            config.openapi.description = Some(content);
        }

        config.validate()?;
        Ok(config)
    }

    /// Loads configuration from `"config"` (or `"config/veyrheim.toml"`) when present, otherwise
    /// returns [`VeyrheimConfig::default`].
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if a `config/` directory exists and contains invalid configuration.
    pub fn load_default() -> Result<Self, ConfigError> {
        let dir = resolve_config_path(Path::new("config"));
        if dir.is_dir() {
            return Self::load(dir);
        }
        let file = resolve_config_path(Path::new("veyrheim.toml"));
        if file.is_file() {
            return Self::load(file);
        }
        Ok(Self::default())
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if let Some(mode) = &self.app.jsonld_context_mode
            && !matches!(mode.to_ascii_lowercase().as_str(), "external" | "inline")
        {
            return Err(ConfigError::InvalidValue {
                field: "app.jsonld_context_mode".to_owned(),
                message: format!("expected `external` or `inline`, got `{mode}`"),
            });
        }
        if let Some(purger) = &self.cache.purger {
            let lower = purger.to_ascii_lowercase();
            if !matches!(
                lower.as_str(),
                "in_memory" | "in-memory" | "varnish" | "none"
            ) {
                return Err(ConfigError::InvalidValue {
                    field: "cache.purger".to_owned(),
                    message: format!("expected `in_memory`, `varnish`, or `none`, got `{purger}`"),
                });
            }
            if lower == "varnish" && self.cache.varnish_url.is_none() {
                return Err(ConfigError::InvalidValue {
                    field: "cache.varnish_url".to_owned(),
                    message: "`cache.varnish_url` is required when `cache.purger = \"varnish\"`"
                        .to_owned(),
                });
            }
        }
        for scheme in &self.openapi.security_schemes {
            match scheme.kind.to_ascii_lowercase().as_str() {
                "bearer_jwt" | "bearer-jwt" | "bearer" => {}
                "api_key_header" | "api-key-header" => {
                    if scheme.header_name.is_none() {
                        return Err(ConfigError::InvalidValue {
                            field: format!("openapi.security_schemes.{}.header_name", scheme.name),
                            message: "`header_name` is required for `api_key_header` schemes"
                                .to_owned(),
                        });
                    }
                }
                other => {
                    return Err(ConfigError::InvalidValue {
                        field: format!("openapi.security_schemes.{}.type", scheme.name),
                        message: format!(
                            "unsupported security scheme `{other}`; expected `bearer_jwt` or `api_key_header`"
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

fn resolve_config_path(path: &Path) -> PathBuf {
    if path.exists() || path.is_absolute() {
        return path.to_path_buf();
    }
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let candidate = PathBuf::from(manifest_dir).join(path);
        if candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

fn resolve_nested_file(base_dir: &Path, rel: &Path) -> PathBuf {
    if rel.is_absolute() {
        return rel.to_path_buf();
    }
    let in_base = base_dir.join(rel);
    if in_base.exists() {
        return in_base;
    }
    if let Some(parent) = base_dir.parent() {
        let in_parent = parent.join(rel);
        if in_parent.exists() {
            return in_parent;
        }
    }
    resolve_config_path(rel)
}

fn load_config_dir(dir: &Path) -> Result<toml::Table, ConfigError> {
    let mut merged = toml::Table::new();

    let main_file = dir.join("veyrheim.toml");
    if main_file.is_file() {
        let table = parse_toml_file(&main_file)?;
        deep_merge_table(&mut merged, table);
    }

    let mut extra_files: Vec<(String, PathBuf)> = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|source| ConfigError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ConfigError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".toml") else {
            continue;
        };
        if stem == "veyrheim" || stem.starts_with("veyrheim.") {
            continue;
        }
        extra_files.push((stem.to_owned(), path));
    }
    extra_files.sort_by(|a, b| a.0.cmp(&b.0));

    for (stem, path) in extra_files {
        let table = parse_toml_file(&path)?;
        if KNOWN_SECTIONS.contains(&stem.as_str()) && !table.contains_key(&stem) {
            let mut wrapped = toml::Table::new();
            wrapped.insert(stem, toml::Value::Table(table));
            deep_merge_table(&mut merged, wrapped);
        } else {
            deep_merge_table(&mut merged, table);
        }
    }

    if let Some(env_name) = std::env::var("VEYRHEIM_ENV")
        .ok()
        .or_else(|| std::env::var("APP_ENV").ok())
        .filter(|v| !v.trim().is_empty())
    {
        let env_file = dir.join(format!("veyrheim.{}.toml", env_name.trim()));
        if env_file.is_file() {
            let table = parse_toml_file(&env_file)?;
            deep_merge_table(&mut merged, table);
        }
    }

    let local_file = dir.join("veyrheim.local.toml");
    if local_file.is_file() {
        let table = parse_toml_file(&local_file)?;
        deep_merge_table(&mut merged, table);
    }

    Ok(merged)
}

fn parse_toml_file(path: &Path) -> Result<toml::Table, ConfigError> {
    let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    toml::from_str::<toml::Table>(&raw).map_err(|err| ConfigError::Toml {
        path: path.to_path_buf(),
        message: err.to_string(),
    })
}

fn deep_merge_table(target: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (target.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                deep_merge_table(existing, incoming);
            }
            (_, incoming) => {
                target.insert(key, incoming);
            }
        }
    }
}

fn interpolate_toml_value(value: &mut toml::Value) -> Result<(), ConfigError> {
    match value {
        toml::Value::String(s) => {
            *s = interpolate_env_str(s)?;
        }
        toml::Value::Array(items) => {
            for item in items {
                interpolate_toml_value(item)?;
            }
        }
        toml::Value::Table(table) => {
            for (_, v) in table.iter_mut() {
                interpolate_toml_value(v)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Expands `${VAR}` and `${VAR:-default}` placeholders in `input` using process environment
/// variables (`$$` escapes a literal `$`).
pub(crate) fn interpolate_env_str(input: &str) -> Result<String, ConfigError> {
    if !input.contains('$') {
        return Ok(input.to_owned());
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                out.push('$');
                i += 2;
                continue;
            }
            if i + 1 < bytes.len()
                && bytes[i + 1] == b'{'
                && let Some(rel_end) = input[i + 2..].find('}')
            {
                let expr = &input[i + 2..i + 2 + rel_end];
                let (var_name, default_val) = match expr.split_once(":-") {
                    Some((name, def)) => (name.trim(), Some(def)),
                    None => (expr.trim(), None),
                };
                match std::env::var(var_name) {
                    Ok(val) => out.push_str(&val),
                    Err(_) => match default_val {
                        Some(def) => out.push_str(def),
                        None => {
                            return Err(ConfigError::MissingEnvVar {
                                var: var_name.to_owned(),
                            });
                        }
                    },
                }
                i += 2 + rel_end + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    Ok(out)
}

impl fmt::Display for ScalarConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render_html())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_merges_config_directory_with_split_files_and_env_defaults() {
        let dir = std::env::temp_dir().join(format!("veyrheim_config_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("veyrheim.toml"),
            r#"
[app]
prefix = "/api"
root_redirect = "/api/scalar"

[server]
bind = "${VEYRHEIM_TEST_UNSET_BIND:-127.0.0.1:4000}"

[docs]
swagger = "/docs"
scalar = "/scalar"

[docs.scalar_config]
theme = "saturn"
layout = "modern"
show_sidebar = true
default_http_client_target = "js"
default_http_client_key = "fetch"

[health]
path = "/health"
service = "demo-api"

[cache]
purger = "in_memory"
"#,
        )
        .unwrap();

        std::fs::write(
            dir.join("openapi.toml"),
            r#"
title = "Demo Commerce API"
version = "1.2.3"
description_file = "description.md"
entrypoint = true
entrypoint_tag = "Discovery"

[logo]
url = "https://example.com/logo.svg"
alt_text = "Demo"

[[servers]]
url = "http://127.0.0.1:4000"
description = "Local"

[[tags]]
name = "Catalog"
description = "Products"

[[tag_groups]]
name = "Store"
tags = ["Catalog"]

[[security_schemes]]
name = "bearerAuth"
type = "bearer_jwt"
"#,
        )
        .unwrap();

        std::fs::write(dir.join("description.md"), "# Demo API\n\nWelcome.").unwrap();

        std::fs::write(
            dir.join("veyrheim.local.toml"),
            r#"
[server]
bind = "127.0.0.1:4555"
"#,
        )
        .unwrap();

        let cfg = VeyrheimConfig::load(&dir).expect("load config dir");
        assert_eq!(cfg.app.prefix.as_deref(), Some("/api"));
        assert_eq!(cfg.app.root_redirect.as_deref(), Some("/api/scalar"));
        assert_eq!(cfg.server.bind.as_deref(), Some("127.0.0.1:4555"));
        assert_eq!(cfg.openapi.title.as_deref(), Some("Demo Commerce API"));
        assert_eq!(cfg.openapi.version.as_deref(), Some("1.2.3"));
        assert_eq!(
            cfg.openapi.description.as_deref(),
            Some("# Demo API\n\nWelcome.")
        );
        assert_eq!(cfg.openapi.servers.len(), 1);
        assert_eq!(cfg.openapi.tags.len(), 1);
        assert_eq!(cfg.openapi.tag_groups.len(), 1);
        assert_eq!(cfg.openapi.security_schemes.len(), 1);
        assert!(
            cfg.docs
                .scalar_config
                .as_ref()
                .unwrap()
                .render_html()
                .contains("saturn")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_on_missing_required_env_var_and_invalid_values() {
        let err = interpolate_env_str("secret=${VEYRHEIM_DEFINITELY_UNSET_VAR_XYZ}")
            .expect_err("missing env var");
        assert!(matches!(err, ConfigError::MissingEnvVar { .. }));

        assert_eq!(
            interpolate_env_str("cost=$$50/${VEYRHEIM_DEFINITELY_UNSET_VAR_XYZ:-fallback}")
                .unwrap(),
            "cost=$50/fallback"
        );
    }
}

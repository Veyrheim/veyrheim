//! Applies parsed [`crate::config::VeyrheimConfig`] onto [`crate::http::App`].

use std::path::Path;

use crate::config::{ConfigError, VeyrheimConfig};
use crate::http::app::{App, HealthRouteConfig};
use crate::jsonld::ContextMode;

impl App {
    /// Loads TOML configuration from `path` (a file or `config/` directory) and returns a
    /// configured [`App`] with interface-tagged auto-discovery enabled (unless
    /// `app.auto_discover = false` in config).
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if the configuration cannot be read, interpolated, or parsed.
    pub fn from_config(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let config = VeyrheimConfig::load(path)?;
        Ok(Self::with_config(&config))
    }

    /// Loads default configuration from `config/` (or `veyrheim.toml`) when present and enables
    /// full resource and service auto-discovery.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if an existing `config/` directory contains invalid configuration.
    pub fn auto() -> Result<Self, ConfigError> {
        let config = VeyrheimConfig::load_default()?;
        Ok(Self::with_config(&config))
    }

    /// Builds an [`App`] pre-configured from a parsed [`VeyrheimConfig`].
    #[must_use]
    pub fn with_config(config: &VeyrheimConfig) -> Self {
        let mut app = Self::new();

        if let Some(prefix) = &config.app.prefix {
            app = app.prefix(prefix.clone());
        }
        if let Some(target) = &config.app.root_redirect {
            app = app.root_redirect(target.clone());
        }
        if let Some(allow) = config.app.allow_json_media_type_alias {
            app = app.allow_json_media_type_alias(allow);
        }
        if let Some(mode) = config.app.jsonld_context_mode.as_deref() {
            let parsed = if mode.eq_ignore_ascii_case("inline") {
                ContextMode::Inline
            } else {
                ContextMode::External
            };
            app = app.jsonld_context_mode(parsed);
        }
        if config.app.disable_entrypoint == Some(true) {
            app = app.disable_entrypoint();
        } else if let Some(entry_path) = &config.app.entrypoint_path {
            app = app.entrypoint_path(entry_path.clone());
        }
        if let Some(hydra_path) = &config.app.hydra_docs_path {
            app = app.hydra_docs_path(hydra_path.clone());
        }
        if let Some(bind) = &config.server.bind {
            app = app.bind_addr(bind.clone());
        }

        #[cfg(feature = "auto-discovery")]
        if config.app.auto_discover.unwrap_or(true) {
            app = app.discover();
        }

        app = apply_docs_config(app, config);
        app = apply_health_config(app, config);
        app = apply_cache_config(app, config);
        app = apply_openapi_config(app, config);
        app
    }
}

fn apply_docs_config(mut app: App, config: &VeyrheimConfig) -> App {
    #[cfg(feature = "openapi")]
    if let Some(swagger) = &config.docs.swagger {
        app = app.docs(swagger.clone());
    }
    #[cfg(feature = "redoc")]
    if let Some(redoc) = &config.docs.redoc {
        app = app.redoc(redoc.clone());
    }
    #[cfg(feature = "scalar")]
    {
        if let Some(scalar) = &config.docs.scalar {
            app = app.scalar(scalar.clone());
        }
        if let Some(scalar_cfg) = &config.docs.scalar_config {
            app = app.scalar_html(scalar_cfg.render_html());
        }
    }
    let _ = config;
    app
}

fn apply_health_config(mut app: App, config: &VeyrheimConfig) -> App {
    let Some(health) = &config.health else {
        return app;
    };
    if health.enabled == Some(false) {
        return app;
    }
    let path = health.path.clone().unwrap_or_else(|| "/health".to_owned());
    let service = health
        .service
        .clone()
        .or_else(|| config.openapi.title.clone())
        .unwrap_or_else(|| "veyrheim-api".to_owned());
    let version = health
        .version
        .clone()
        .or_else(|| config.openapi.version.clone())
        .unwrap_or_else(|| "0.1.0".to_owned());
    let tag = health
        .tag
        .clone()
        .unwrap_or_else(|| "Operations".to_owned());
    app = app.health(HealthRouteConfig {
        path,
        service,
        version,
        tag,
    });
    app
}

fn apply_cache_config(mut app: App, config: &VeyrheimConfig) -> App {
    #[cfg(feature = "cache")]
    {
        if let Some(purger) = config.cache.purger.as_deref() {
            match purger.to_ascii_lowercase().as_str() {
                "in_memory" | "in-memory" => {
                    app = app.cache_purger(crate::cache::InMemoryCachePurger::new());
                }
                #[cfg(feature = "varnish")]
                "varnish" => {
                    if let Some(url) = &config.cache.varnish_url {
                        app = app
                            .cache_purger(crate::cache::VarnishBanPurger::new(vec![url.clone()]));
                    }
                }
                _ => {}
            }
        }
        if let Some(headers) = &config.cache.default_headers {
            let vary: &'static [&'static str] = match &headers.vary {
                Some(items) => {
                    let leaked: Vec<&'static str> = items
                        .iter()
                        .map(|s| -> &'static str { Box::leak(s.clone().into_boxed_str()) })
                        .collect();
                    Box::leak(leaked.into_boxed_slice())
                }
                None => &["Accept", "Authorization"],
            };
            app = app.default_cache_headers(crate::core::CacheHeadersConfig {
                max_age: headers.max_age,
                shared_max_age: headers.shared_max_age,
                stale_while_revalidate: headers.stale_while_revalidate,
                stale_if_error: headers.stale_if_error,
                public: headers.public,
                vary,
                etag: headers.etag.unwrap_or(true),
            });
        }
    }
    let _ = config;
    app
}

fn apply_openapi_config(mut app: App, config: &VeyrheimConfig) -> App {
    #[cfg(feature = "openapi")]
    {
        let oa = &config.openapi;
        let has_any = oa.title.is_some()
            || oa.version.is_some()
            || oa.description.is_some()
            || oa.terms_of_service.is_some()
            || oa.contact.is_some()
            || oa.license.is_some()
            || oa.external_docs.is_some()
            || !oa.servers.is_empty()
            || !oa.tags.is_empty()
            || !oa.tag_groups.is_empty()
            || oa.logo.is_some()
            || oa.entrypoint.is_some()
            || !oa.security_schemes.is_empty();
        if !has_any {
            return app;
        }

        let mut info = crate::openapi::OpenApiInfo::new(
            oa.title.as_deref().unwrap_or("Veyrheim API"),
            oa.version.as_deref().unwrap_or("0.1.0"),
        );
        if let Some(desc) = &oa.description {
            info = info.with_description(desc.clone());
        }
        if let Some(tos) = &oa.terms_of_service {
            info = info.with_terms_of_service(tos.clone());
        }
        if let Some(contact) = &oa.contact {
            info = info.with_contact(
                contact.name.clone(),
                contact.url.clone(),
                contact.email.clone(),
            );
        }
        if let Some(license) = &oa.license {
            info = info.with_license(license.name.clone(), license.url.clone());
        }
        if let Some(ext) = &oa.external_docs {
            info = info.with_external_docs(ext.url.clone(), ext.description.clone());
        }
        for server in &oa.servers {
            info = info.with_server(server.url.clone(), server.description.clone());
        }
        for tag in &oa.tags {
            info = info.with_tag(tag.name.clone(), tag.description.clone());
        }
        for group in &oa.tag_groups {
            info = info.with_tag_group(group.name.clone(), group.tags.clone());
        }
        if let Some(logo) = &oa.logo {
            info = info.with_logo(logo.url.clone(), logo.alt_text.clone());
        }
        if oa.entrypoint == Some(true) {
            info = info.with_entrypoint();
        } else if oa.entrypoint == Some(false) {
            info = info.hide_entrypoint();
        }
        if let Some(entry_tag) = &oa.entrypoint_tag {
            info = info.with_entrypoint_tag(entry_tag.clone());
        }
        for scheme in &oa.security_schemes {
            match scheme.kind.to_ascii_lowercase().as_str() {
                "bearer_jwt" | "bearer-jwt" | "bearer" => {
                    info = info.with_bearer_jwt_auth(scheme.name.clone());
                }
                "api_key_header" | "api-key-header" => {
                    if let Some(header) = &scheme.header_name {
                        info = info.with_api_key_header(scheme.name.clone(), header.clone());
                    }
                }
                _ => {}
            }
        }
        app = app.openapi_info(info);
    }
    let _ = config;
    app
}

//! Mercure real-time JSON-LD update publishing for **Veyrheim**.
//!
//! Implements the [Mercure protocol](https://mercure.rocks/spec) as a composable `Processor`
//! decorator so real-time broadcasting can be enabled declaratively via `#[api(mercure)]` +
//! `App::mercure(...)` or attached explicitly via `App::decorate_processor` without touching
//! domain resources or persistence code.
//!
//! - RFC 8288 discovery `Link: <hub_url>; rel="mercure"` header formatting via
//!   [`build_mercure_link_header`].
//! - Pluggable [`MercurePublisher`] trait with [`HttpMercurePublisher`] (`reqwest` + HS256 JWT
//!   signing) and [`InMemoryMercurePublisher`] for testing.
//! - [`MercureProcessorDecorator`] / [`ErasedMercureDecorator`] publishing canonical JSON-LD
//!   payloads on `POST`/`PUT`/`PATCH` and `{ "@id": "<iri>" }` tombstones on `DELETE`.

use std::future::Future;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use serde::Serialize;
use serde_json::json;
use thiserror::Error;
use veyrheim_core::{
    ApiError, ApiResource, BoxFuture, ErasedProcessor, HttpMethod, MercureMetadata, ProcessContext,
    Processor,
};
use veyrheim_jsonld::{ContextMode, SerializeOptions, serialize_item_with_options};

/// RFC 8288 `Link` relation name for Mercure hub discovery.
pub const MERCURE_LINK_REL: &str = "mercure";

/// Formats the RFC 8288 `Link` header advertising a Mercure hub URL.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     veyrheim_mercure::build_mercure_link_header("https://hub.example.com/.well-known/mercure"),
///     r#"<https://hub.example.com/.well-known/mercure>; rel="mercure""#
/// );
/// ```
pub fn build_mercure_link_header(hub_url: &str) -> String {
    format!("<{hub_url}>; rel=\"{MERCURE_LINK_REL}\"")
}

/// Errors produced when publishing updates to a Mercure hub.
#[derive(Debug, Error)]
pub enum MercureError {
    /// Failed to sign a publisher JWT.
    #[error("failed to sign Mercure publisher JWT: {0}")]
    Jwt(String),
    /// Network or HTTP client transport error while contacting the Mercure hub.
    #[error("failed to reach Mercure hub: {0}")]
    Transport(#[from] reqwest::Error),
    /// The Mercure hub responded with a non-2xx HTTP status code.
    #[error("Mercure hub rejected update with HTTP {status}: {body}")]
    HubRejected {
        /// HTTP status code returned by the hub.
        status: u16,
        /// Response body returned by the hub.
        body: String,
    },
    /// Failed to serialize JSON-LD payload for Mercure dispatch.
    #[error("failed to serialize Mercure JSON-LD payload: {0}")]
    Serialization(String),
}

/// Single Mercure protocol update sent to a hub (`POST /.well-known/mercure`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MercureUpdate {
    /// Topic IRIs notified by this update (at least one).
    pub topics: Vec<String>,
    /// Serialized JSON-LD payload string.
    pub data: String,
    /// When `true`, sends `private=on` so only authorized subscribers receive this update.
    pub private: bool,
    /// Optional SSE event `id`.
    pub id: Option<String>,
    /// Optional SSE event `type` (for example `"Book"`).
    pub event_type: Option<String>,
    /// Optional SSE reconnection delay in milliseconds.
    pub retry: Option<u64>,
}

impl MercureUpdate {
    /// Builds a new [`MercureUpdate`] targeting `topics` with JSON-LD `data`.
    pub fn new(topics: Vec<String>, data: impl Into<String>) -> Self {
        Self {
            topics,
            data: data.into(),
            private: false,
            id: None,
            event_type: None,
            retry: None,
        }
    }

    /// Converts this update into `application/x-www-form-urlencoded` `(key, value)` pairs
    /// matching the Mercure specification.
    pub fn to_form_pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = Vec::with_capacity(self.topics.len() + 5);
        for topic in &self.topics {
            pairs.push(("topic", topic.clone()));
        }
        pairs.push(("data", self.data.clone()));
        if self.private {
            pairs.push(("private", "on".to_owned()));
        }
        if let Some(id) = &self.id {
            pairs.push(("id", id.clone()));
        }
        if let Some(ty) = &self.event_type {
            pairs.push(("type", ty.clone()));
        }
        if let Some(retry) = self.retry {
            pairs.push(("retry", retry.to_string()));
        }
        pairs
    }

    /// Encodes this update as an `application/x-www-form-urlencoded` body matching the Mercure
    /// specification.
    pub fn to_form_urlencoded(&self) -> String {
        self.to_form_pairs()
            .into_iter()
            .map(|(k, v)| format!("{k}={}", percent_encode_form(&v)))
            .collect::<Vec<_>>()
            .join("&")
    }
}

fn percent_encode_form(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// Pluggable Mercure hub publisher backend.
pub trait MercurePublisher: Send + Sync + 'static {
    /// Publishes `update` to the Mercure hub and returns the hub-assigned event ID.
    fn publish(
        &self,
        update: MercureUpdate,
    ) -> impl Future<Output = Result<String, MercureError>> + Send;
}

/// Object-safe erased bridge over [`MercurePublisher`].
pub trait ErasedMercurePublisher: Send + Sync + 'static {
    /// Invokes [`MercurePublisher::publish`] through dynamic dispatch.
    fn publish_erased(&self, update: MercureUpdate) -> BoxFuture<'_, Result<String, MercureError>>;
}

impl<P: MercurePublisher> ErasedMercurePublisher for P {
    fn publish_erased(&self, update: MercureUpdate) -> BoxFuture<'_, Result<String, MercureError>> {
        Box::pin(self.publish(update))
    }
}

#[derive(Clone)]
enum PublisherAuth {
    StaticToken(String),
    Hs256Secret(String),
}

#[derive(Serialize)]
struct MercureJwtClaims {
    mercure: MercurePublishClaim,
    exp: usize,
}

#[derive(Serialize)]
struct MercurePublishClaim {
    publish: Vec<&'static str>,
}

/// Production HTTP Mercure publisher built on [`reqwest::Client`].
///
/// Supports either a pre-signed static publisher JWT ([`Self::with_bearer_jwt`]) or automatic
/// short-lived HS256 JWT signing from a shared secret ([`Self::with_hs256_secret`]).
#[derive(Clone)]
pub struct HttpMercurePublisher {
    hub_url: String,
    auth: PublisherAuth,
    client: reqwest::Client,
}

impl HttpMercurePublisher {
    /// Creates an [`HttpMercurePublisher`] authenticating with a static Bearer JWT.
    pub fn with_bearer_jwt(hub_url: impl Into<String>, bearer_jwt: impl Into<String>) -> Self {
        Self {
            hub_url: hub_url.into(),
            auth: PublisherAuth::StaticToken(bearer_jwt.into()),
            client: reqwest::Client::new(),
        }
    }

    /// Creates an [`HttpMercurePublisher`] that signs fresh HS256 publisher JWTs (`publish: ["*"]`)
    /// using `secret`.
    pub fn with_hs256_secret(hub_url: impl Into<String>, secret: impl Into<String>) -> Self {
        Self {
            hub_url: hub_url.into(),
            auth: PublisherAuth::Hs256Secret(secret.into()),
            client: reqwest::Client::new(),
        }
    }

    /// Overrides the underlying [`reqwest::Client`] (for custom timeouts or TLS config).
    #[must_use]
    pub fn with_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    /// Returns the configured Mercure hub URL.
    pub fn hub_url(&self) -> &str {
        &self.hub_url
    }

    fn resolve_token(&self) -> Result<String, MercureError> {
        match &self.auth {
            PublisherAuth::StaticToken(tok) => Ok(tok.clone()),
            PublisherAuth::Hs256Secret(secret) => {
                let exp = usize::try_from((Utc::now() + Duration::minutes(5)).timestamp())
                    .unwrap_or(usize::MAX);
                let claims = MercureJwtClaims {
                    mercure: MercurePublishClaim { publish: vec!["*"] },
                    exp,
                };
                let key = EncodingKey::from_secret(secret.as_bytes())
                    .map_err(|err| MercureError::Jwt(err.to_string()))?;
                encode(&Header::default(), &claims, &key)
                    .map_err(|err| MercureError::Jwt(err.to_string()))
            }
        }
    }
}

impl MercurePublisher for HttpMercurePublisher {
    async fn publish(&self, update: MercureUpdate) -> Result<String, MercureError> {
        let token = self.resolve_token()?;
        let encoded = update.to_form_urlencoded();
        let resp = self
            .client
            .post(&self.hub_url)
            .bearer_auth(token)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(encoded)
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(MercureError::HubRejected {
                status: status.as_u16(),
                body,
            });
        }
        Ok(body)
    }
}

/// In-memory [`MercurePublisher`] recording every published update for fast unit and integration
/// tests.
#[derive(Debug, Default, Clone)]
pub struct InMemoryMercurePublisher {
    updates: Arc<Mutex<Vec<MercureUpdate>>>,
}

impl InMemoryMercurePublisher {
    /// Creates an empty [`InMemoryMercurePublisher`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a snapshot of all published updates in publication order.
    pub fn updates(&self) -> Vec<MercureUpdate> {
        self.updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Clears all recorded updates.
    pub fn clear(&self) {
        self.updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

impl MercurePublisher for InMemoryMercurePublisher {
    fn publish(
        &self,
        update: MercureUpdate,
    ) -> impl Future<Output = Result<String, MercureError>> + Send {
        let mut guard = self
            .updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = format!("urn:uuid:mercure-{}", guard.len() + 1);
        guard.push(update);
        std::future::ready(Ok(id))
    }
}

/// Controls how resource updates are formatted into Mercure topics and payloads.
#[derive(Debug, Clone)]
pub struct MercureOptions {
    /// Optional absolute origin prepended to relative resource IRIs (for example
    /// `"https://api.example.com"`).
    pub base_url: Option<String>,
    /// Marks updates `private=on` on the Mercure hub.
    pub private: bool,
    /// Also notifies the collection topic (`base_path`) on create/update/delete.
    pub include_collection: bool,
    /// Additional static topics notified on every change.
    pub extra_topics: Vec<String>,
    /// JSON-LD `@context` mode used when serializing update payloads.
    pub context_mode: ContextMode,
    /// Optional API route prefix (for example `"/api"`) prepended to `/contexts/{ShortName}`.
    pub api_prefix: String,
    /// Optional Hydra documentation path used when `context_mode` is `Inline`.
    pub docs_jsonld_path: Option<String>,
    /// When `true`, publishing failures are logged via `tracing::warn!` without failing the HTTP
    /// write response. Defaults to `false` (surfaces hub errors).
    pub fail_open: bool,
}

impl Default for MercureOptions {
    fn default() -> Self {
        Self {
            base_url: None,
            private: false,
            include_collection: true,
            extra_topics: Vec::new(),
            context_mode: ContextMode::External,
            api_prefix: String::new(),
            docs_jsonld_path: None,
            fail_open: false,
        }
    }
}

impl MercureOptions {
    /// Builds [`MercureOptions`] from compile-time [`MercureMetadata`] declared on a resource.
    pub fn from_metadata(meta: MercureMetadata) -> Self {
        Self {
            private: meta.private,
            include_collection: meta.include_collection,
            extra_topics: meta.topics.iter().map(|s| (*s).to_owned()).collect(),
            ..Self::default()
        }
    }

    fn format_topic(&self, iri: &str) -> String {
        if let Some(base) = &self.base_url {
            if iri.starts_with("http://") || iri.starts_with("https://") {
                iri.to_owned()
            } else {
                format!("{}{iri}", base.trim_end_matches('/'))
            }
        } else {
            iri.to_owned()
        }
    }

    fn build_topics(&self, item_iri: &str, collection_iri: &str) -> Vec<String> {
        let mut topics = vec![self.format_topic(item_iri)];
        if self.include_collection {
            topics.push(self.format_topic(collection_iri));
        }
        for extra in &self.extra_topics {
            topics.push(self.format_topic(extra));
        }
        topics
    }
}

/// Static [`Processor`] decorator wrapping a concrete processor `P` to publish JSON-LD updates
/// via a [`MercurePublisher`].
pub struct MercureProcessorDecorator<R, P, Pub> {
    inner: P,
    publisher: Arc<Pub>,
    options: MercureOptions,
    _marker: PhantomData<fn() -> R>,
}

impl<R, P, Pub> MercureProcessorDecorator<R, P, Pub> {
    /// Wraps `inner` with Mercure publishing using `publisher` and `options`.
    pub const fn new(inner: P, publisher: Arc<Pub>, options: MercureOptions) -> Self {
        Self {
            inner,
            publisher,
            options,
            _marker: PhantomData,
        }
    }
}

impl<R, P, Pub> Processor<R, R, R, R::UriVariables> for MercureProcessorDecorator<R, P, Pub>
where
    R: ApiResource,
    P: Processor<R, R, R, R::UriVariables>,
    Pub: MercurePublisher,
{
    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        let fallback_iri = data.iri();
        let result = self.inner.process(data, ctx).await?;
        publish_after_process(
            result.as_ref(),
            &fallback_iri,
            ctx,
            self.publisher.as_ref(),
            &self.options,
        )
        .await?;
        Ok(result)
    }
}

/// Object-safe [`ErasedProcessor`] decorator for runtime attachment via
/// `App::decorate_processor` or `App::mercure(...)`.
pub struct ErasedMercureDecorator<R: ApiResource> {
    inner: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    publisher: Arc<dyn ErasedMercurePublisher>,
    options: MercureOptions,
}

impl<R: ApiResource> ErasedMercureDecorator<R> {
    /// Wraps an erased processor handle with Mercure publishing.
    pub fn new(
        inner: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        publisher: Arc<dyn ErasedMercurePublisher>,
        options: MercureOptions,
    ) -> Self {
        Self {
            inner,
            publisher,
            options,
        }
    }
}

impl<R: ApiResource> Processor<R, R, R, R::UriVariables> for ErasedMercureDecorator<R> {
    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        let fallback_iri = data.iri();
        let result = self.inner.process_erased(data, ctx).await?;
        publish_after_process_erased(
            result.as_ref(),
            &fallback_iri,
            ctx,
            self.publisher.as_ref(),
            &self.options,
        )
        .await?;
        Ok(result)
    }
}

/// Erased processor handle type alias used by [`mercure_decorator`].
pub type SharedErasedProcessor<R> =
    Arc<dyn ErasedProcessor<R, R, R, <R as ApiResource>::UriVariables>>;

/// Convenience factory producing a closure compatible with `App::decorate_processor::<R, _>(...)`.
pub fn mercure_decorator<R, Pub>(
    publisher: Arc<Pub>,
    options: MercureOptions,
) -> impl Fn(SharedErasedProcessor<R>) -> SharedErasedProcessor<R> + Send + Sync + 'static
where
    R: ApiResource,
    Pub: MercurePublisher,
{
    let erased_pub: Arc<dyn ErasedMercurePublisher> = publisher;
    move |inner| {
        Arc::new(ErasedMercureDecorator::new(
            inner,
            Arc::clone(&erased_pub),
            options.clone(),
        ))
    }
}

fn build_update_for_result<R: ApiResource>(
    result: Option<&R>,
    fallback_iri: &str,
    ctx: &ProcessContext<R, R::UriVariables>,
    options: &MercureOptions,
) -> Result<Option<MercureUpdate>, ApiError> {
    let is_delete = ctx.operation().method == HttpMethod::Delete;
    let (item_iri, json_value) = if is_delete {
        let iri = ctx
            .previous_data()
            .map_or_else(|| fallback_iri.to_owned(), ApiResource::iri);
        (iri.clone(), json!({ "@id": iri }))
    } else if let Some(saved) = result {
        let iri = saved.iri();
        let value = serialize_item_with_options(
            saved,
            &SerializeOptions {
                context_mode: options.context_mode,
                api_prefix: &options.api_prefix,
                docs_jsonld_path: options.docs_jsonld_path.as_deref(),
                ..SerializeOptions::default()
            },
        )?;
        (iri, value)
    } else {
        return Ok(None);
    };

    let data = serde_json::to_string(&json_value).map_err(|err| {
        ApiError::internal(format!("Failed to encode Mercure JSON-LD payload: {err}"))
    })?;
    let mut update =
        MercureUpdate::new(options.build_topics(&item_iri, R::METADATA.base_path), data);
    update.private = options.private;
    update.event_type = Some(R::METADATA.short_name.to_owned());
    Ok(Some(update))
}

async fn publish_after_process<R: ApiResource, Pub: MercurePublisher>(
    result: Option<&R>,
    fallback_iri: &str,
    ctx: &ProcessContext<R, R::UriVariables>,
    publisher: &Pub,
    options: &MercureOptions,
) -> Result<(), ApiError> {
    let Some(update) = build_update_for_result(result, fallback_iri, ctx, options)? else {
        return Ok(());
    };
    if let Err(err) = publisher.publish(update).await {
        if options.fail_open {
            tracing::warn!(error = %err, resource = R::METADATA.short_name, "Mercure publish failed (fail_open enabled)");
        } else {
            return Err(ApiError::internal(err.to_string()));
        }
    }
    Ok(())
}

async fn publish_after_process_erased<R: ApiResource>(
    result: Option<&R>,
    fallback_iri: &str,
    ctx: &ProcessContext<R, R::UriVariables>,
    publisher: &dyn ErasedMercurePublisher,
    options: &MercureOptions,
) -> Result<(), ApiError> {
    let Some(update) = build_update_for_result(result, fallback_iri, ctx, options)? else {
        return Ok(());
    };
    if let Err(err) = publisher.publish_erased(update).await {
        if options.fail_open {
            tracing::warn!(error = %err, resource = R::METADATA.short_name, "Mercure publish failed (fail_open enabled)");
        } else {
            return Err(ApiError::internal(err.to_string()));
        }
    }
    Ok(())
}

/// The crate version string from `Cargo.toml`.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_mercure::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

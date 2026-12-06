//! IRI/tag-based cache invalidation ([`CachePurger`], [`InMemoryCachePurger`],
//! [`InvalidatingProcessorDecorator`], and opt-in `VarnishBanPurger` behind the `varnish`
//! feature).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use thiserror::Error;

use crate::cache::headers::extract_cache_tags;
use crate::core::{
    ApiError, ApiResource, BoxFuture, ErasedProcessor, HttpMethod, ProcessContext, Processor,
};

/// Default Varnish / Souin regex ban header used by [`VarnishBanPurger`].
#[cfg(feature = "varnish")]
pub const DEFAULT_BAN_HEADER: &str = "Veyrheim-Ban-Regex";

/// Errors produced by [`CachePurger`] implementations.
#[derive(Debug, Error)]
pub enum CacheError {
    /// Network or HTTP client transport failure while reaching the cache proxy.
    #[cfg(feature = "varnish")]
    #[error("failed to reach HTTP cache proxy: {0}")]
    Transport(#[from] reqwest::Error),
    /// The cache proxy rejected the purge / `BAN` request with a non-2xx status code.
    #[error("cache proxy rejected purge with HTTP {status}: {body}")]
    ProxyRejected {
        /// HTTP status code returned by the cache proxy.
        status: u16,
        /// Response body returned by the proxy.
        body: String,
    },
    /// Custom cache purger backend failure.
    #[error("cache purge failed: {0}")]
    Custom(String),
}

/// Pluggable HTTP cache invalidator keyed by canonical resource IRIs and tags.
pub trait CachePurger: Send + Sync + 'static {
    /// Purges every cached HTTP representation tagged with any IRI in `iris`.
    fn purge(&self, iris: &[String]) -> impl Future<Output = Result<(), CacheError>> + Send;
}

/// Object-safe erased bridge over [`CachePurger`].
pub trait ErasedCachePurger: Send + Sync + 'static {
    /// Invokes [`CachePurger::purge`] through dynamic dispatch.
    fn purge_erased<'a>(&'a self, iris: &'a [String]) -> BoxFuture<'a, Result<(), CacheError>>;
}

impl<P: CachePurger> ErasedCachePurger for P {
    fn purge_erased<'a>(&'a self, iris: &'a [String]) -> BoxFuture<'a, Result<(), CacheError>> {
        Box::pin(self.purge(iris))
    }
}

/// Varnish / Souin HTTP `BAN` purger sending a regex matching invalidated IRIs in
/// `Veyrheim-Ban-Regex` (or a custom header).
#[cfg(feature = "varnish")]
#[derive(Clone)]
pub struct VarnishBanPurger {
    proxy_urls: Vec<String>,
    ban_header: String,
    client: reqwest::Client,
}

#[cfg(feature = "varnish")]
impl VarnishBanPurger {
    /// Creates a [`VarnishBanPurger`] targeting one or more Varnish / Souin proxy URLs (for
    /// example `vec!["http://varnish:80".to_owned()]`).
    pub fn new(proxy_urls: Vec<String>) -> Self {
        Self {
            proxy_urls,
            ban_header: DEFAULT_BAN_HEADER.to_owned(),
            client: reqwest::Client::new(),
        }
    }

    /// Overrides the ban header name (defaults to `Veyrheim-Ban-Regex`).
    #[must_use]
    pub fn with_ban_header(mut self, header: impl Into<String>) -> Self {
        self.ban_header = header.into();
        self
    }

    /// Overrides the underlying [`reqwest::Client`].
    #[must_use]
    pub fn with_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    /// Builds the regex matching any IRI tag in `iris` inside a comma-separated `Cache-Tags`
    /// header.
    pub fn build_ban_regex(iris: &[String]) -> String {
        let escaped: Vec<String> = iris.iter().map(|s| escape_regex_literal(s)).collect();
        format!("(^|,)({})(,|$)", escaped.join("|"))
    }
}

#[cfg(feature = "varnish")]
fn escape_regex_literal(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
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

#[cfg(feature = "varnish")]
impl CachePurger for VarnishBanPurger {
    async fn purge(&self, iris: &[String]) -> Result<(), CacheError> {
        if iris.is_empty() || self.proxy_urls.is_empty() {
            return Ok(());
        }
        let regex = Self::build_ban_regex(iris);
        let ban_method = reqwest::Method::from_bytes(b"BAN").expect("valid HTTP method BAN");

        for url in &self.proxy_urls {
            let resp = self
                .client
                .request(ban_method.clone(), url)
                .header(&self.ban_header, &regex)
                .send()
                .await?;
            let status = resp.status();
            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                return Err(CacheError::ProxyRejected {
                    status: status.as_u16(),
                    body,
                });
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct InMemoryPurgerState {
    batches: Vec<Vec<String>>,
    entries: HashMap<String, (Vec<u8>, HashSet<String>)>,
}

/// In-memory [`CachePurger`] with an optional tag-indexed response store — ideal for tests and
/// single-node applications.
#[derive(Default, Clone)]
pub struct InMemoryCachePurger {
    state: Arc<Mutex<InMemoryPurgerState>>,
}

impl InMemoryCachePurger {
    /// Creates an empty [`InMemoryCachePurger`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a cached representation under `cache_key` tagged with `tags`.
    pub fn store(&self, cache_key: impl Into<String>, tags: Vec<String>, payload: Vec<u8>) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .entries
            .insert(cache_key.into(), (payload, tags.into_iter().collect()));
    }

    /// Looks up a previously stored cached payload by `cache_key`.
    pub fn get(&self, cache_key: &str) -> Option<Vec<u8>> {
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.entries.get(cache_key).map(|(bytes, _)| bytes.clone())
    }

    /// Returns every purge batch recorded so far.
    pub fn purged_batches(&self) -> Vec<Vec<String>> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .batches
            .clone()
    }

    /// Returns a flattened list of all purged IRI tags in order.
    pub fn purged_tags(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .batches
            .iter()
            .flatten()
            .cloned()
            .collect()
    }

    /// Clears recorded purge history and cached entries.
    pub fn clear(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.batches.clear();
        guard.entries.clear();
    }
}

impl CachePurger for InMemoryCachePurger {
    fn purge(&self, iris: &[String]) -> impl Future<Output = Result<(), CacheError>> + Send {
        if !iris.is_empty() {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.batches.push(iris.to_vec());
            let purge_set: HashSet<&str> = iris.iter().map(String::as_str).collect();
            guard
                .entries
                .retain(|_, (_, tags)| !tags.iter().any(|tag| purge_set.contains(tag.as_str())));
        }
        std::future::ready(Ok(()))
    }
}

/// Static [`Processor`] decorator automatically invalidating affected resource & collection IRIs
/// through a [`CachePurger`] after every write or delete.
pub struct InvalidatingProcessorDecorator<R, P, Purger> {
    inner: P,
    purger: Arc<Purger>,
    fail_open: bool,
    _marker: PhantomData<fn() -> R>,
}

impl<R, P, Purger> InvalidatingProcessorDecorator<R, P, Purger> {
    /// Wraps `inner` with automatic IRI cache invalidation using `purger`.
    pub const fn new(inner: P, purger: Arc<Purger>) -> Self {
        Self {
            inner,
            purger,
            fail_open: false,
            _marker: PhantomData,
        }
    }

    /// When enabled, cache proxy purge errors are logged rather than failing the write response.
    #[must_use]
    pub const fn fail_open(mut self, fail_open: bool) -> Self {
        self.fail_open = fail_open;
        self
    }
}

fn handle_purge_result(
    result: Result<(), CacheError>,
    fail_open: bool,
    short_name: &str,
) -> Result<(), ApiError> {
    if let Err(err) = result {
        if fail_open {
            tracing::warn!(
                error = %err,
                resource = short_name,
                "cache purge failed (fail_open enabled)"
            );
        } else {
            return Err(ApiError::internal(err.to_string()));
        }
    }
    Ok(())
}

impl<R, P, Purger> Processor<R, R, R, R::UriVariables>
    for InvalidatingProcessorDecorator<R, P, Purger>
where
    R: ApiResource,
    P: Processor<R, R, R, R::UriVariables>,
    Purger: CachePurger,
{
    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        let fallback_iri = data.iri();
        let result = self.inner.process(data, ctx).await?;
        let tags = collect_invalidation_iris(result.as_ref(), &fallback_iri, ctx);
        handle_purge_result(
            self.purger.purge(&tags).await,
            self.fail_open,
            R::METADATA.short_name,
        )?;
        Ok(result)
    }
}

/// Object-safe processor decorator for runtime attachment via `App::cache_purger(...)` or
/// `App::decorate_processor(...)`.
pub struct ErasedInvalidatingDecorator<R: ApiResource> {
    inner: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    purger: Arc<dyn ErasedCachePurger>,
    fail_open: bool,
}

impl<R: ApiResource> ErasedInvalidatingDecorator<R> {
    /// Wraps an erased processor handle with IRI cache invalidation.
    pub fn new(
        inner: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        purger: Arc<dyn ErasedCachePurger>,
        fail_open: bool,
    ) -> Self {
        Self {
            inner,
            purger,
            fail_open,
        }
    }
}

impl<R: ApiResource> Processor<R, R, R, R::UriVariables> for ErasedInvalidatingDecorator<R> {
    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        let fallback_iri = data.iri();
        let result = self.inner.process_erased(data, ctx).await?;
        let tags = collect_invalidation_iris(result.as_ref(), &fallback_iri, ctx);
        handle_purge_result(
            self.purger.purge_erased(&tags).await,
            self.fail_open,
            R::METADATA.short_name,
        )?;
        Ok(result)
    }
}

/// Erased processor handle type alias used by [`cache_invalidation_decorator`].
pub type SharedErasedProcessor<R> =
    Arc<dyn ErasedProcessor<R, R, R, <R as ApiResource>::UriVariables>>;

/// Convenience factory producing a closure compatible with `App::decorate_processor::<R, _>(...)`.
pub fn cache_invalidation_decorator<R, Purger>(
    purger: Arc<Purger>,
) -> impl Fn(SharedErasedProcessor<R>) -> SharedErasedProcessor<R> + Send + Sync + 'static
where
    R: ApiResource,
    Purger: CachePurger,
{
    let erased_purger: Arc<dyn ErasedCachePurger> = purger;
    move |inner| {
        Arc::new(ErasedInvalidatingDecorator::new(
            inner,
            Arc::clone(&erased_purger),
            false,
        ))
    }
}

/// Computes the deduplicated list of IRIs to purge after a `POST`, `PUT`, `PATCH`, or `DELETE`
/// operation (collection base path, item IRI, and any related IRIs from previous/updated state).
pub fn collect_invalidation_iris<R: ApiResource>(
    result: Option<&R>,
    fallback_iri: &str,
    ctx: &ProcessContext<R, R::UriVariables>,
) -> Vec<String> {
    let mut tags = BTreeSet::new();
    tags.insert(R::METADATA.base_path.to_owned());

    if ctx.operation().method == HttpMethod::Delete {
        let iri = ctx
            .previous_data()
            .map_or_else(|| fallback_iri.to_owned(), ApiResource::iri);
        tags.insert(iri);
    }

    if let Some(prev) = ctx.previous_data() {
        tags.insert(prev.iri());
        if let Ok(val) = serde_json::to_value(prev.to_read_dto()) {
            for tag in extract_cache_tags(&val) {
                tags.insert(tag);
            }
        }
    }

    if let Some(saved) = result {
        tags.insert(saved.iri());
        if let Ok(val) = serde_json::to_value(saved.to_read_dto()) {
            for tag in extract_cache_tags(&val) {
                tags.insert(tag);
            }
        }
    }

    tags.into_iter().collect()
}

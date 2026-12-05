//! State provider and processor traits, typed operation contexts, and internal erasure bridges.
//!
//! As decided in ADR 0001, public traits use native `impl Future<...> + Send` (allowing callers
//! to write plain `async fn` in `impl` blocks without `#[async_trait]`), while internal
//! object-safe erasure traits allow runtime registry storage, subresource routing, and dynamic
//! decoration.

use std::collections::BTreeMap;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ApiError, ApiResource, OperationMetadata, OrderSpec, Page, PaginationInput, SingleId,
    StateRegistry, UriVariables,
};

/// Heap-allocated, `Send` boxed future used across object-safe erased provider/processor seams.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Authenticated caller identity exposed through operation contexts.
///
/// Populated by pluggable authenticators (Phase 4); defaults to `None` for anonymous requests.
///
/// # Examples
///
/// ```
/// use veyrheim_core::Principal;
///
/// let user = Principal::new("user-42", vec!["ROLE_USER".to_owned()]);
/// assert!(user.has_role("ROLE_USER"));
/// assert!(!user.has_role("ROLE_ADMIN"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    subject: String,
    roles: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    claims: BTreeMap<String, Value>,
}

impl Principal {
    /// Creates a new [`Principal`] with a subject identifier and granted roles.
    pub fn new(subject: impl Into<String>, roles: Vec<String>) -> Self {
        Self {
            subject: subject.into(),
            roles,
            claims: BTreeMap::new(),
        }
    }

    /// Attaches an extra claim value (for example `"email"` or `"tenant_id"` from a JWT).
    #[must_use]
    pub fn with_claim(mut self, key: impl Into<String>, value: Value) -> Self {
        self.claims.insert(key.into(), value);
        self
    }

    /// Returns the unique subject identifier (for example user ID or JWT `sub`).
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// Returns all roles granted to this principal.
    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    /// Returns `true` if the principal holds `role`.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|r| r == role)
    }

    /// Returns an extra claim attached to this principal, if present.
    pub fn claim(&self, key: &str) -> Option<&Value> {
        self.claims.get(key)
    }
}

/// Typed context passed to [`ItemProvider::provide`].
#[derive(Debug)]
pub struct ItemContext<R: ApiResource, V = <R as ApiResource>::UriVariables> {
    uri_variables: V,
    operation: &'static OperationMetadata,
    user: Option<Principal>,
    _resource: PhantomData<fn() -> R>,
}

impl<R: ApiResource, V> ItemContext<R, V> {
    /// Creates a new [`ItemContext`].
    pub const fn new(
        uri_variables: V,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> Self {
        Self {
            uri_variables,
            operation,
            user,
            _resource: PhantomData,
        }
    }

    /// Returns the typed URI variables extracted from the request path.
    pub const fn uri_variables(&self) -> &V {
        &self.uri_variables
    }

    /// Returns static metadata for the active operation.
    pub const fn operation(&self) -> &'static OperationMetadata {
        self.operation
    }

    /// Returns the authenticated principal, if any.
    pub const fn user(&self) -> Option<&Principal> {
        self.user.as_ref()
    }
}

impl<R: ApiResource, Id> ItemContext<R, SingleId<Id>> {
    /// Convenience accessor returning the parsed single resource identifier.
    pub const fn id(&self) -> &Id {
        self.uri_variables.id()
    }
}

/// Typed context passed to [`CollectionProvider::provide`].
#[derive(Debug)]
pub struct CollectionContext<R: ApiResource, V = ()> {
    uri_variables: V,
    filters: R::Filters,
    order: OrderSpec<R::Filterable>,
    pagination: PaginationInput,
    operation: &'static OperationMetadata,
    user: Option<Principal>,
}

impl<R: ApiResource, V> CollectionContext<R, V> {
    /// Creates a [`CollectionContext`] with empty filters and default ordering.
    pub fn new(
        uri_variables: V,
        pagination: PaginationInput,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> Self {
        Self {
            uri_variables,
            filters: R::Filters::default(),
            order: OrderSpec::default(),
            pagination,
            operation,
            user,
        }
    }

    /// Creates a [`CollectionContext`] carrying parsed filters and ordering.
    pub const fn with_query(
        uri_variables: V,
        filters: R::Filters,
        order: OrderSpec<R::Filterable>,
        pagination: PaginationInput,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> Self {
        Self {
            uri_variables,
            filters,
            order,
            pagination,
            operation,
            user,
        }
    }

    /// Returns the typed URI variables (`()` for top-level collections, or parent identifiers for
    /// subresources).
    pub const fn uri_variables(&self) -> &V {
        &self.uri_variables
    }

    /// Returns the parsed, strongly typed filters for this resource.
    pub const fn filters(&self) -> &R::Filters {
        &self.filters
    }

    /// Returns the parsed, strongly typed ordering specification for this resource.
    pub const fn order(&self) -> &OrderSpec<R::Filterable> {
        &self.order
    }

    /// Returns the validated pagination parameters.
    pub const fn pagination(&self) -> &PaginationInput {
        &self.pagination
    }

    /// Returns static metadata for the active operation.
    pub const fn operation(&self) -> &'static OperationMetadata {
        self.operation
    }

    /// Returns the authenticated principal, if any.
    pub const fn user(&self) -> Option<&Principal> {
        self.user.as_ref()
    }
}

/// Typed context passed to [`Processor::process`].
#[derive(Debug)]
pub struct ProcessContext<R: ApiResource, V = <R as ApiResource>::UriVariables> {
    uri_variables: Option<V>,
    previous_data: Option<R>,
    operation: &'static OperationMetadata,
    user: Option<Principal>,
}

impl<R: ApiResource, V> ProcessContext<R, V> {
    /// Creates a new [`ProcessContext`].
    pub const fn new(
        uri_variables: Option<V>,
        previous_data: Option<R>,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> Self {
        Self {
            uri_variables,
            previous_data,
            operation,
            user,
        }
    }

    /// Returns the parsed URI variables (`None` for collection `POST`, `Some` for item writes).
    pub const fn uri_variables(&self) -> Option<&V> {
        self.uri_variables.as_ref()
    }

    /// Returns the resource loaded by the item provider prior to applying changes (`None` on
    /// `POST`, `Some` on `PUT`, `PATCH`, and `DELETE`).
    pub const fn previous_data(&self) -> Option<&R> {
        self.previous_data.as_ref()
    }

    /// Returns static metadata for the active operation.
    pub const fn operation(&self) -> &'static OperationMetadata {
        self.operation
    }

    /// Returns the authenticated principal, if any.
    pub const fn user(&self) -> Option<&Principal> {
        self.user.as_ref()
    }
}

impl<R: ApiResource, Id> ProcessContext<R, SingleId<Id>> {
    /// Convenience accessor returning the parsed single identifier when present.
    pub fn id(&self) -> Option<&Id> {
        self.uri_variables.as_ref().map(SingleId::id)
    }
}

/// State provider responsible for loading a single resource item.
///
/// Returning `Ok(None)` causes the HTTP layer to respond with `404 Not Found`.
///
/// Implementors can write plain `async fn provide(...)` without any proc-macro attribute.
pub trait ItemProvider<R: ApiResource, V: UriVariables = <R as ApiResource>::UriVariables>:
    Send + Sync + 'static
{
    /// Loads the resource identified by `ctx`, or returns `Ok(None)` if it does not exist.
    fn provide(
        &self,
        ctx: &ItemContext<R, V>,
    ) -> impl Future<Output = Result<Option<R>, ApiError>> + Send;

    /// Optional startup factory invoked by `App::build()` when this provider was not explicitly
    /// registered via `App::provider(...)`.
    ///
    /// Generated automatically by `#[veyrheim::provider(...)]`.
    ///
    /// # Errors
    ///
    /// Returns the Rust type name of a missing shared state dependency if one was not registered
    /// via `App::state(...)`.
    fn from_registry(_registry: &StateRegistry) -> Result<Option<Self>, &'static str>
    where
        Self: Sized,
    {
        Ok(None)
    }
}

/// State provider responsible for loading a paginated collection of resources.
///
/// Implementors can write plain `async fn provide(...)` without any proc-macro attribute.
pub trait CollectionProvider<R: ApiResource, V: UriVariables = ()>: Send + Sync + 'static {
    /// Loads a [`Page`] of resources matching the request context.
    fn provide(
        &self,
        ctx: &CollectionContext<R, V>,
    ) -> impl Future<Output = Result<Page<R>, ApiError>> + Send;

    /// Optional startup factory invoked by `App::build()` when this provider was not explicitly
    /// registered via `App::provider(...)`.
    ///
    /// Generated automatically by `#[veyrheim::provider(...)]`.
    ///
    /// # Errors
    ///
    /// Returns the Rust type name of a missing shared state dependency if one was not registered
    /// via `App::state(...)`.
    fn from_registry(_registry: &StateRegistry) -> Result<Option<Self>, &'static str>
    where
        Self: Sized,
    {
        Ok(None)
    }
}

/// State processor responsible for persisting or deleting a resource.
///
/// Returning `Ok(Some(output))` serializes `output` with the operation's success status code
/// (`201 Created` for `POST`, `200 OK` for `PUT`/`PATCH`); returning `Ok(None)` produces
/// `204 No Content`.
///
/// Implementors can write plain `async fn process(...)` without any proc-macro attribute.
pub trait Processor<
    R: ApiResource,
    Input: Send + 'static = R,
    Output: Send + 'static = R,
    V: UriVariables = <R as ApiResource>::UriVariables,
>: Send + Sync + 'static
{
    /// Processes the incoming `data` for the operation described in `ctx`.
    fn process(
        &self,
        data: Input,
        ctx: &ProcessContext<R, V>,
    ) -> impl Future<Output = Result<Option<Output>, ApiError>> + Send;

    /// Optional startup factory invoked by `App::build()` when this processor was not explicitly
    /// registered via `App::processor(...)`.
    ///
    /// Generated automatically by `#[veyrheim::processor(...)]`.
    ///
    /// # Errors
    ///
    /// Returns the Rust type name of a missing shared state dependency if one was not registered
    /// via `App::state(...)`.
    fn from_registry(_registry: &StateRegistry) -> Result<Option<Self>, &'static str>
    where
        Self: Sized,
    {
        Ok(None)
    }
}

/// Object-safe erased bridge over [`ItemProvider`] used internally by the registry and HTTP layer.
pub trait ErasedItemProvider<R: ApiResource, V: UriVariables = <R as ApiResource>::UriVariables>:
    Send + Sync + 'static
{
    /// Invokes [`ItemProvider::provide`] through dynamic dispatch.
    fn provide_erased<'a>(
        &'a self,
        ctx: &'a ItemContext<R, V>,
    ) -> BoxFuture<'a, Result<Option<R>, ApiError>>;
}

impl<R, V, T> ErasedItemProvider<R, V> for T
where
    R: ApiResource,
    V: UriVariables,
    T: ItemProvider<R, V>,
{
    fn provide_erased<'a>(
        &'a self,
        ctx: &'a ItemContext<R, V>,
    ) -> BoxFuture<'a, Result<Option<R>, ApiError>> {
        Box::pin(self.provide(ctx))
    }
}

/// Object-safe erased bridge over [`CollectionProvider`] used internally by the registry and HTTP
/// layer.
pub trait ErasedCollectionProvider<R: ApiResource, V: UriVariables = ()>:
    Send + Sync + 'static
{
    /// Invokes [`CollectionProvider::provide`] through dynamic dispatch.
    fn provide_erased<'a>(
        &'a self,
        ctx: &'a CollectionContext<R, V>,
    ) -> BoxFuture<'a, Result<Page<R>, ApiError>>;
}

impl<R, V, T> ErasedCollectionProvider<R, V> for T
where
    R: ApiResource,
    V: UriVariables,
    T: CollectionProvider<R, V>,
{
    fn provide_erased<'a>(
        &'a self,
        ctx: &'a CollectionContext<R, V>,
    ) -> BoxFuture<'a, Result<Page<R>, ApiError>> {
        Box::pin(self.provide(ctx))
    }
}

/// Object-safe erased bridge over a subresource [`CollectionProvider<R, V>`] that parses raw path
/// segments into typed `V` before invoking the provider.
pub trait ErasedSubresourceCollectionProvider<R: ApiResource>: Send + Sync + 'static {
    /// Parses `segments` into the subresource's typed [`UriVariables`] and invokes the provider.
    fn provide_subresource<'a>(
        &'a self,
        segments: &'a [(&'a str, &'a str)],
        filters: R::Filters,
        order: OrderSpec<R::Filterable>,
        pagination: PaginationInput,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Page<R>, ApiError>>;
}

/// Concrete adapter turning an `Arc<P>` (where `P: CollectionProvider<R, V>`) into an
/// [`ErasedSubresourceCollectionProvider<R>`].
pub struct SubresourceCollectionAdapter<R, V, P> {
    provider: Arc<P>,
    _marker: PhantomData<fn() -> (R, V)>,
}

impl<R, V, P> SubresourceCollectionAdapter<R, V, P> {
    /// Wraps a resolved `Arc<P>` provider for subresource dispatch.
    pub const fn new(provider: Arc<P>) -> Self {
        Self {
            provider,
            _marker: PhantomData,
        }
    }
}

impl<R, V, P> ErasedSubresourceCollectionProvider<R> for SubresourceCollectionAdapter<R, V, P>
where
    R: ApiResource,
    V: UriVariables,
    P: CollectionProvider<R, V>,
{
    fn provide_subresource<'a>(
        &'a self,
        segments: &'a [(&'a str, &'a str)],
        filters: R::Filters,
        order: OrderSpec<R::Filterable>,
        pagination: PaginationInput,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Page<R>, ApiError>> {
        Box::pin(async move {
            let vars = V::parse_segments(segments)?;
            let ctx = CollectionContext::<R, V>::with_query(
                vars, filters, order, pagination, operation, user,
            );
            self.provider.provide(&ctx).await
        })
    }
}

/// Object-safe erased bridge over [`Processor`] used internally by the registry and HTTP layer.
pub trait ErasedProcessor<
    R: ApiResource,
    Input: Send + 'static = R,
    Output: Send + 'static = R,
    V: UriVariables = <R as ApiResource>::UriVariables,
>: Send + Sync + 'static
{
    /// Invokes [`Processor::process`] through dynamic dispatch.
    fn process_erased<'a>(
        &'a self,
        data: Input,
        ctx: &'a ProcessContext<R, V>,
    ) -> BoxFuture<'a, Result<Option<Output>, ApiError>>;
}

impl<R, Input, Output, V, T> ErasedProcessor<R, Input, Output, V> for T
where
    R: ApiResource,
    Input: Send + 'static,
    Output: Send + 'static,
    V: UriVariables,
    T: Processor<R, Input, Output, V>,
{
    fn process_erased<'a>(
        &'a self,
        data: Input,
        ctx: &'a ProcessContext<R, V>,
    ) -> BoxFuture<'a, Result<Option<Output>, ApiError>> {
        Box::pin(self.process(data, ctx))
    }
}

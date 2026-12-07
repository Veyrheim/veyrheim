//! Pipeline lifecycle hooks (`PreRead` .. `PostProcess`) and queue-friendly async message
//! dispatching (`AsyncMessage`, `MessageDispatcher`, `AsyncDispatchProcessor`).

use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::{
    ApiError, ApiResource, BoxFuture, OperationMetadata, Principal, ProcessContext, Processor,
    ResourceMetadata, UriVariables,
};

/// Ordered stages of a Veyrheim HTTP request pipeline where [`LifecycleHook`]s run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookStage {
    /// Runs before invoking the item/collection provider (or before deserialization on `POST`).
    PreRead,
    /// Runs after the item/collection provider returns data.
    PostRead,
    /// Runs before deserializing the incoming JSON-LD / Merge Patch payload.
    PreDeserialize,
    /// Runs after deserialization and before `garde` validation.
    PreValidate,
    /// Runs after validation and before invoking the [`Processor`].
    PreProcess,
    /// Runs after the [`Processor`] succeeds and before serializing the HTTP response.
    PostProcess,
}

/// Event payload passed to [`LifecycleHook::on_event`].
#[derive(Debug)]
pub struct HookEvent<'a> {
    /// Active pipeline stage.
    pub stage: HookStage,
    /// Metadata for the target API resource.
    pub resource: &'static ResourceMetadata,
    /// Metadata for the active operation.
    pub operation: &'static OperationMetadata,
    /// Authenticated caller, if any.
    pub user: Option<&'a Principal>,
    /// Optional serialized JSON snapshot associated with this stage.
    pub payload: Option<&'a Value>,
}

/// Extensibility hook invoked across pipeline stages (logging, auditing, tenant context, or
/// custom guards).
///
/// Returning `Err(ApiError)` aborts the request immediately with a JSON-LD error response.
pub trait LifecycleHook: Send + Sync + 'static {
    /// Handles a pipeline stage event.
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send;
}

/// Object-safe erased bridge over [`LifecycleHook`].
pub trait ErasedLifecycleHook: Send + Sync + 'static {
    /// Invokes [`LifecycleHook::on_event`] through dynamic dispatch.
    fn on_event_erased<'a>(
        &'a self,
        event: &'a HookEvent<'a>,
    ) -> BoxFuture<'a, Result<(), ApiError>>;
}

impl<H: LifecycleHook> ErasedLifecycleHook for H {
    fn on_event_erased<'a>(
        &'a self,
        event: &'a HookEvent<'a>,
    ) -> BoxFuture<'a, Result<(), ApiError>> {
        Box::pin(self.on_event(event))
    }
}

/// Ordered collection of registered [`LifecycleHook`]s executed by the HTTP layer.
#[derive(Clone, Default)]
pub struct HookRegistry {
    hooks: Vec<Arc<dyn ErasedLifecycleHook>>,
    hook_type_names: Vec<&'static str>,
}

impl HookRegistry {
    /// Creates an empty [`HookRegistry`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`LifecycleHook`] (executed in registration order).
    pub fn push<H: LifecycleHook>(&mut self, hook: H) {
        self.push_erased(Arc::new(hook), std::any::type_name::<H>());
    }

    /// Registers an already-erased [`ErasedLifecycleHook`] (used by startup auto-discovery).
    pub fn push_erased(
        &mut self,
        hook: Arc<dyn ErasedLifecycleHook>,
        hook_type_name: &'static str,
    ) {
        self.hooks.push(hook);
        self.hook_type_names.push(hook_type_name);
    }

    /// Returns the Rust type names of all registered [`LifecycleHook`]s in registration order.
    pub fn hook_type_names(&self) -> &[&'static str] {
        &self.hook_type_names
    }

    /// Returns `true` when no hooks are registered (enables a fast no-op path).
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    /// Dispatches `event` sequentially to every registered hook, stopping at the first error.
    ///
    /// # Errors
    ///
    /// Propagates the first [`ApiError`] returned by any hook.
    pub async fn run(&self, event: &HookEvent<'_>) -> Result<(), ApiError> {
        for hook in &self.hooks {
            hook.on_event_erased(event).await?;
        }
        Ok(())
    }
}

/// Queue-friendly envelope produced by [`AsyncDispatchProcessor`] for background message brokers
/// when an operation enables `messenger`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsyncMessage<T> {
    /// Stable operation name (for example `"post_book"`).
    pub operation_name: String,
    /// Resource short name (for example `"Book"`).
    pub resource_short_name: String,
    /// Matched URI template (for example `"/books"`).
    pub uri_template: String,
    /// Incoming write payload or resource.
    pub data: T,
    /// Previous resource state when available (`PUT`, `PATCH`, `DELETE`).
    pub previous_data: Option<T>,
    /// Authenticated caller who triggered the operation, if any.
    pub user: Option<Principal>,
}

/// Pluggable asynchronous message bus / queue backend (Kafka, NATS, `RabbitMQ`, SQS, Redis Streams,
/// or an in-memory channel in tests).
pub trait MessageDispatcher: Send + Sync + 'static {
    /// Enqueues `message` for asynchronous background processing.
    fn dispatch(
        &self,
        message: AsyncMessage<Value>,
    ) -> impl Future<Output = Result<(), ApiError>> + Send;
}

/// Ready-to-use [`Processor`] adapter that serializes incoming writes into an [`AsyncMessage`] and
/// hands them to a [`MessageDispatcher`], returning `Ok(None)` so operations marked `messenger`
/// respond with `202 Accepted`.
pub struct AsyncDispatchProcessor<D, Input = Value> {
    dispatcher: D,
    _marker: PhantomData<fn(Input)>,
}

impl<D, Input> AsyncDispatchProcessor<D, Input> {
    /// Wraps a [`MessageDispatcher`] as a Veyrheim [`Processor`].
    pub const fn new(dispatcher: D) -> Self {
        Self {
            dispatcher,
            _marker: PhantomData,
        }
    }
}

impl<D, R, Input, Output, V> Processor<R, Input, Output, V> for AsyncDispatchProcessor<D, Input>
where
    D: MessageDispatcher,
    R: ApiResource,
    Input: Serialize + Send + 'static,
    Output: Send + 'static,
    V: UriVariables,
{
    async fn process(
        &self,
        data: Input,
        ctx: &ProcessContext<R, V>,
    ) -> Result<Option<Output>, ApiError> {
        let data_json = serde_json::to_value(&data).map_err(|err| {
            ApiError::internal(format!("Failed to serialize async message: {err}"))
        })?;
        let previous_json = match ctx.previous_data() {
            Some(prev) => Some(prev.to_read_value_for_operation(ctx.operation().name)?),
            None => None,
        };
        let message = AsyncMessage {
            operation_name: ctx.operation().name.to_owned(),
            resource_short_name: R::METADATA.short_name.to_owned(),
            uri_template: ctx.operation().uri_template.to_owned(),
            data: data_json,
            previous_data: previous_json,
            user: ctx.user().cloned(),
        };
        self.dispatcher.dispatch(message).await?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::core::{HttpMethod, OperationKind, PaginationConfig, StatusCode, block_on};

    struct RecordHook {
        label: &'static str,
        log: Arc<Mutex<Vec<&'static str>>>,
        fail: bool,
    }

    impl LifecycleHook for RecordHook {
        fn on_event(
            &self,
            _event: &HookEvent<'_>,
        ) -> impl Future<Output = Result<(), ApiError>> + Send {
            self.log.lock().unwrap().push(self.label);
            if self.fail {
                return std::future::ready(Err(ApiError::forbidden("blocked by hook")));
            }
            std::future::ready(Ok(()))
        }
    }

    #[test]
    fn hook_registry_runs_in_order_and_short_circuits_on_error() {
        static META: ResourceMetadata = ResourceMetadata {
            short_name: "Book",
            rust_type_name: "Book",
            base_path: "/books",
            jsonld_types: &[],
            description: None,
            tag: None,
            properties: &[],
            operations: &[],
            pagination: PaginationConfig::DEFAULT,
            filters: &[],
            default_order: &[],
            property_filter_enabled: false,
            max_depth: None,
            security: None,
            cache_headers: None,
        };
        static OP: OperationMetadata = OperationMetadata {
            name: "book_get",
            kind: OperationKind::Get,
            method: HttpMethod::Get,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: None,
            processor_type: None,
            summary: None,
            description: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            tag: None,
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: None,
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            validation_groups: &[],
            messenger: false,
            cache_headers: None,
        };

        let log = Arc::new(Mutex::new(Vec::new()));
        let mut registry = HookRegistry::new();
        assert!(registry.is_empty());

        registry.push(RecordHook {
            label: "first",
            log: Arc::clone(&log),
            fail: false,
        });
        registry.push(RecordHook {
            label: "second",
            log: Arc::clone(&log),
            fail: true,
        });
        registry.push(RecordHook {
            label: "third",
            log: Arc::clone(&log),
            fail: false,
        });

        assert!(!registry.is_empty());
        assert_eq!(registry.hook_type_names().len(), 3);

        let event = HookEvent {
            stage: HookStage::PreRead,
            resource: &META,
            operation: &OP,
            user: None,
            payload: None,
        };
        let err = block_on(registry.run(&event)).unwrap_err();
        assert_eq!(err.status(), StatusCode::FORBIDDEN);
        assert_eq!(*log.lock().unwrap(), vec!["first", "second"]);
    }
}

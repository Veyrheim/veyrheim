//! Typed provider and processor instance registry with fail-fast startup resolution, typed DTO
//! operation adapters, and optional `inventory` metadata discovery.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    ApiError, ApiResource, BoxFuture, CollectionProvider, ConstraintViolation,
    ErasedCollectionProvider, ErasedItemProvider, ErasedProcessor,
    ErasedSubresourceCollectionProvider, ItemProvider, OperationDtoSchemas, OperationMetadata,
    Principal, ProcessContext, Processor, ResourceMetadata, SubresourceCollectionAdapter,
    TypedSecurityGuard, UriVariables, ValidationContext,
};

/// Role of a state handler referenced by an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingRole {
    /// Item-level [`ItemProvider`].
    ItemProvider,
    /// Collection-level [`CollectionProvider`].
    CollectionProvider,
    /// Write/delete [`Processor`].
    Processor,
}

impl BindingRole {
    /// Returns the builder method name recommended to register this role.
    pub const fn registration_method(self) -> &'static str {
        match self {
            Self::ItemProvider | Self::CollectionProvider => "provider",
            Self::Processor => "processor",
        }
    }
}

impl fmt::Display for BindingRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ItemProvider => f.write_str("ItemProvider"),
            Self::CollectionProvider => f.write_str("CollectionProvider"),
            Self::Processor => f.write_str("Processor"),
        }
    }
}

/// Diagnostic describing a single unregistered provider, processor, or shared state dependency
/// discovered at `App::build()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBinding {
    /// Short name of the resource referencing the missing type.
    pub resource_name: &'static str,
    /// Operation metadata requiring the missing type.
    pub operation: &'static OperationMetadata,
    /// Expected trait role.
    pub role: BindingRole,
    /// Fully qualified Rust type name of the missing provider or processor.
    pub type_name: &'static str,
    /// When `Some`, the provider/processor supports automatic startup construction via
    /// `from_registry` (`#[provider(...)]` / `#[processor(...)]`) but requires this missing shared
    /// state type registered via `App::state(...)`.
    pub missing_state: Option<&'static str>,
}

impl fmt::Display for MissingBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(state_type) = self.missing_state {
            write!(
                f,
                "{} ({} {}): {} `{}` requires shared state `{state_type}` — register it with `.state(...)`",
                self.resource_name,
                self.operation.method.as_str(),
                self.operation.uri_template,
                self.role,
                self.type_name,
            )
        } else {
            write!(
                f,
                "{} ({} {}): missing {} `{}` — register it with `.{}(...)`",
                self.resource_name,
                self.operation.method.as_str(),
                self.operation.uri_template,
                self.role,
                self.type_name,
                self.role.registration_method(),
            )
        }
    }
}

/// Optional compile-time type-checked Rust security guards attached to an operation.
pub struct OperationGuards<R> {
    /// Optional pre-execution / post-read guard (`security_fn = ...`).
    pub security_fn: Option<TypedSecurityGuard<R>>,
    /// Optional post-denormalize guard (`security_post_denormalize_fn = ...`).
    pub security_post_denormalize_fn: Option<TypedSecurityGuard<R>>,
}

impl<R> Clone for OperationGuards<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for OperationGuards<R> {}

impl<R> OperationGuards<R> {
    /// Empty guard set (no Rust guard functions attached).
    pub const NONE: Self = Self {
        security_fn: None,
        security_post_denormalize_fn: None,
    };
}

impl<R> Default for OperationGuards<R> {
    fn default() -> Self {
        Self::NONE
    }
}

/// Output produced by an [`ErasedTypedProcessor`] supporting custom per-operation `input` /
/// `output` DTOs.
#[derive(Debug)]
pub enum TypedResult<R> {
    /// Standard API resource serialized via Veyrheim's JSON-LD item pipeline.
    Resource(R),
    /// Custom output DTO serialized to JSON and wrapped with JSON-LD metadata when an object.
    CustomDto(Value),
}

/// Object-safe bridge executing a write or custom operation whose `Input` and/or `Output` types
/// may differ from `R`.
pub trait ErasedTypedProcessor<R: ApiResource>: Send + Sync + 'static {
    /// Deserializes `body` into the operation's `Input` DTO, invokes the underlying [`Processor`],
    /// and returns either a resource `R` or a custom JSON output DTO.
    fn execute_typed<'a>(
        &'a self,
        body: &'a [u8],
        uri_variables: Option<R::UriVariables>,
        previous_data: Option<R>,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Option<TypedResult<R>>, ApiError>>;
}

/// Function pointer validating a deserialized custom `Input` DTO before processing.
pub type DtoValidator<Input> = fn(&Input) -> Result<(), Vec<ConstraintViolation>>;

/// Adapter for operations declaring custom `input = Input` with standard output `R`.
pub struct TypedInputAdapter<R, Input, Pr> {
    processor: Arc<Pr>,
    validator: Option<DtoValidator<Input>>,
    _marker: PhantomData<fn(Input) -> R>,
}

impl<R, Input, Pr> TypedInputAdapter<R, Input, Pr> {
    /// Wraps a resolved processor `Arc<Pr>`.
    pub const fn new(processor: Arc<Pr>) -> Self {
        Self {
            processor,
            validator: None,
            _marker: PhantomData,
        }
    }

    /// Attaches an optional DTO validation function executed after deserialization.
    #[must_use]
    pub const fn with_validator(mut self, validator: Option<DtoValidator<Input>>) -> Self {
        self.validator = validator;
        self
    }
}

impl<R, Input, Pr> ErasedTypedProcessor<R> for TypedInputAdapter<R, Input, Pr>
where
    R: ApiResource,
    Input: DeserializeOwned + Send + 'static,
    Pr: Processor<R, Input, R, R::UriVariables>,
{
    fn execute_typed<'a>(
        &'a self,
        body: &'a [u8],
        uri_variables: Option<R::UriVariables>,
        previous_data: Option<R>,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Option<TypedResult<R>>, ApiError>> {
        Box::pin(async move {
            let input: Input = deserialize_typed_input(body)?;
            if let Some(validate) = self.validator {
                validate(&input).map_err(ApiError::validation)?;
            }
            let ctx = ProcessContext::<R, R::UriVariables>::new(
                uri_variables,
                previous_data,
                operation,
                user,
            );
            let out = self.processor.process(input, &ctx).await?;
            Ok(out.map(TypedResult::Resource))
        })
    }
}

/// Adapter for operations declaring custom `input = Input` AND custom `output = Output`.
pub struct TypedIoAdapter<R, Input, Output, Pr> {
    processor: Arc<Pr>,
    validator: Option<DtoValidator<Input>>,
    _marker: PhantomData<fn(Input) -> (R, Output)>,
}

impl<R, Input, Output, Pr> TypedIoAdapter<R, Input, Output, Pr> {
    /// Wraps a resolved processor `Arc<Pr>`.
    pub const fn new(processor: Arc<Pr>) -> Self {
        Self {
            processor,
            validator: None,
            _marker: PhantomData,
        }
    }

    /// Attaches an optional DTO validation function executed after deserialization.
    #[must_use]
    pub const fn with_validator(mut self, validator: Option<DtoValidator<Input>>) -> Self {
        self.validator = validator;
        self
    }
}

impl<R, Input, Output, Pr> ErasedTypedProcessor<R> for TypedIoAdapter<R, Input, Output, Pr>
where
    R: ApiResource,
    Input: DeserializeOwned + Send + 'static,
    Output: Serialize + Send + 'static,
    Pr: Processor<R, Input, Output, R::UriVariables>,
{
    fn execute_typed<'a>(
        &'a self,
        body: &'a [u8],
        uri_variables: Option<R::UriVariables>,
        previous_data: Option<R>,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Option<TypedResult<R>>, ApiError>> {
        Box::pin(async move {
            let input: Input = deserialize_typed_input(body)?;
            if let Some(validate) = self.validator {
                validate(&input).map_err(ApiError::validation)?;
            }
            let ctx = ProcessContext::<R, R::UriVariables>::new(
                uri_variables,
                previous_data,
                operation,
                user,
            );
            let out = self.processor.process(input, &ctx).await?;
            serialize_custom_output(out)
        })
    }
}

/// Adapter for operations using standard resource input `R` with a custom `output = Output`.
pub struct TypedOutputAdapter<R, Output, Pr> {
    processor: Arc<Pr>,
    _marker: PhantomData<fn(R) -> Output>,
}

impl<R, Output, Pr> TypedOutputAdapter<R, Output, Pr> {
    /// Wraps a resolved processor `Arc<Pr>`.
    pub const fn new(processor: Arc<Pr>) -> Self {
        Self {
            processor,
            _marker: PhantomData,
        }
    }
}

impl<R, Output, Pr> ErasedTypedProcessor<R> for TypedOutputAdapter<R, Output, Pr>
where
    R: ApiResource,
    Output: Serialize + Send + 'static,
    Pr: Processor<R, R, Output, R::UriVariables>,
{
    fn execute_typed<'a>(
        &'a self,
        body: &'a [u8],
        uri_variables: Option<R::UriVariables>,
        previous_data: Option<R>,
        operation: &'static OperationMetadata,
        user: Option<Principal>,
    ) -> BoxFuture<'a, Result<Option<TypedResult<R>>, ApiError>> {
        Box::pin(async move {
            let resource = if let Some(prev) = &previous_data {
                let mut current = prev.clone();
                if !body.is_empty() {
                    if operation.method == crate::HttpMethod::Patch {
                        current.apply_patch_bytes_for_operation(operation.name, body)?;
                    } else {
                        current.apply_write_bytes_for_operation(operation.name, body)?;
                    }
                }
                current
            } else {
                R::from_write_bytes_for_operation(operation.name, body)?
            };
            let val_ctx = ValidationContext::new(operation.validation_groups);
            resource
                .validate_resource(&val_ctx)
                .map_err(ApiError::validation)?;

            let ctx = ProcessContext::<R, R::UriVariables>::new(
                uri_variables,
                previous_data,
                operation,
                user,
            );
            let out = self.processor.process(resource, &ctx).await?;
            serialize_custom_output(out)
        })
    }
}

fn serialize_custom_output<R, Output: Serialize>(
    out: Option<Output>,
) -> Result<Option<TypedResult<R>>, ApiError> {
    out.map(|dto| {
        serde_json::to_value(dto)
            .map(TypedResult::CustomDto)
            .map_err(|err| {
                ApiError::internal(format!("Failed to serialize custom output DTO: {err}"))
            })
    })
    .transpose()
}

fn deserialize_typed_input<Input: DeserializeOwned>(body: &[u8]) -> Result<Input, ApiError> {
    if body.is_empty() {
        serde_json::from_value(Value::Null)
            .map_err(|err| ApiError::bad_request(format!("Invalid input payload: {err}")))
    } else {
        serde_json::from_slice(body)
            .map_err(|err| ApiError::bad_request(format!("Invalid input payload: {err}")))
    }
}

/// Registry storing concrete provider/processor instances and shared application state keyed by
/// [`TypeId`].
///
/// A single registered struct may satisfy multiple provider/processor traits across one or more
/// operations, or providers/processors annotated with `#[veyrheim::provider(...)]` /
/// `#[veyrheim::processor(...)]` can construct themselves once at startup from shared state
/// registered with [`StateRegistry::insert_state`] (`App::state`). At application build time,
/// every operation resolves and clones its `Arc` handles once so HTTP request handling performs
/// zero map lookups.
///
/// # Examples
///
/// ```
/// use veyrheim_core::StateRegistry;
///
/// struct MyProvider {
///     prefix: &'static str,
/// }
///
/// let mut registry = StateRegistry::new();
/// registry.insert(MyProvider { prefix: "book" });
/// let fetched = registry.get::<MyProvider>().unwrap();
/// assert_eq!(fetched.prefix, "book");
/// ```
#[derive(Debug, Default)]
pub struct StateRegistry {
    instances: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
    states: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
    instance_type_names: Vec<&'static str>,
    state_type_names: Vec<&'static str>,
}

impl StateRegistry {
    /// Creates an empty [`StateRegistry`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a provider or processor instance.
    ///
    /// Re-registering the same concrete type replaces the previously stored instance.
    pub fn insert<T: Send + Sync + 'static>(&mut self, instance: T) {
        let name = type_name::<T>();
        if self
            .instances
            .insert(TypeId::of::<T>(), Arc::new(instance))
            .is_none()
        {
            self.instance_type_names.push(name);
        }
    }

    /// Registers a shared application dependency (such as a database connection pool or HTTP
    /// client) made available to `#[provider(...)]` / `#[processor(...)]` startup factories.
    ///
    /// Re-registering the same type replaces the previously stored value.
    pub fn insert_state<S: Send + Sync + 'static>(&mut self, state: S) {
        let name = type_name::<S>();
        if self
            .states
            .insert(TypeId::of::<S>(), Arc::new(state))
            .is_none()
        {
            self.state_type_names.push(name);
        }
    }

    /// Returns the Rust type names of all registered provider/processor instances in registration
    /// order.
    pub fn instance_type_names(&self) -> &[&'static str] {
        &self.instance_type_names
    }

    /// Returns the Rust type names of all registered shared state dependencies in registration
    /// order.
    pub fn state_type_names(&self) -> &[&'static str] {
        &self.state_type_names
    }

    /// Looks up a previously registered concrete provider/processor instance by type.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.instances
            .get(&TypeId::of::<T>())
            .and_then(|arc| Arc::clone(arc).downcast::<T>().ok())
    }

    /// Looks up a previously registered shared state dependency by type.
    pub fn get_state<S: Send + Sync + 'static>(&self) -> Option<Arc<S>> {
        self.states
            .get(&TypeId::of::<S>())
            .and_then(|arc| Arc::clone(arc).downcast::<S>().ok())
    }

    /// Clones a shared state dependency registered via [`StateRegistry::insert_state`].
    ///
    /// # Errors
    ///
    /// Returns `std::any::type_name::<S>()` if `S` has not been registered.
    pub fn resolve_state<S: Clone + Send + Sync + 'static>(&self) -> Result<S, &'static str> {
        self.get_state::<S>()
            .map(|arc| (*arc).clone())
            .ok_or_else(type_name::<S>)
    }

    fn resolve_concrete<T: Send + Sync + 'static>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
        role: BindingRole,
        from_registry: impl FnOnce(&Self) -> Result<Option<T>, &'static str>,
    ) -> Result<Arc<T>, MissingBinding> {
        if let Some(arc) = self.get::<T>() {
            return Ok(arc);
        }
        match from_registry(self) {
            Ok(Some(instance)) => Ok(Arc::new(instance)),
            Ok(None) => Err(MissingBinding {
                resource_name,
                operation,
                role,
                type_name: type_name::<T>(),
                missing_state: None,
            }),
            Err(missing_state) => Err(MissingBinding {
                resource_name,
                operation,
                role,
                type_name: type_name::<T>(),
                missing_state: Some(missing_state),
            }),
        }
    }

    /// Resolves a registered concrete type `P` as an erased [`ItemProvider`], falling back to
    /// [`ItemProvider::from_registry`] when `P` was not explicitly registered.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered and cannot be constructed from
    /// shared state.
    pub fn resolve_item_provider<R, V, P>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedItemProvider<R, V>>, MissingBinding>
    where
        R: ApiResource,
        V: UriVariables,
        P: ItemProvider<R, V>,
    {
        let resolved = self.resolve_concrete::<P>(
            resource_name,
            operation,
            BindingRole::ItemProvider,
            P::from_registry,
        )?;
        let erased: Arc<dyn ErasedItemProvider<R, V>> = resolved;
        Ok(erased)
    }

    /// Resolves a registered concrete type `P` as an erased [`CollectionProvider`], falling back
    /// to [`CollectionProvider::from_registry`] when `P` was not explicitly registered.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered and cannot be constructed from
    /// shared state.
    pub fn resolve_collection_provider<R, V, P>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedCollectionProvider<R, V>>, MissingBinding>
    where
        R: ApiResource,
        V: UriVariables,
        P: CollectionProvider<R, V>,
    {
        let resolved = self.resolve_concrete::<P>(
            resource_name,
            operation,
            BindingRole::CollectionProvider,
            P::from_registry,
        )?;
        let erased: Arc<dyn ErasedCollectionProvider<R, V>> = resolved;
        Ok(erased)
    }

    /// Resolves a registered concrete type `P` as an erased subresource [`CollectionProvider`],
    /// falling back to [`CollectionProvider::from_registry`] when `P` was not explicitly
    /// registered.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered and cannot be constructed from
    /// shared state.
    pub fn resolve_subresource_collection_provider<R, V, P>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedSubresourceCollectionProvider<R>>, MissingBinding>
    where
        R: ApiResource,
        V: UriVariables,
        P: CollectionProvider<R, V>,
    {
        let resolved = self.resolve_concrete::<P>(
            resource_name,
            operation,
            BindingRole::CollectionProvider,
            P::from_registry,
        )?;
        let erased: Arc<dyn ErasedSubresourceCollectionProvider<R>> =
            Arc::new(SubresourceCollectionAdapter::<R, V, P>::new(resolved));
        Ok(erased)
    }

    /// Resolves a concrete [`Processor`] handle (`Arc<Pr>`).
    fn resolve_processor_concrete<R, Input, Output, V, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<Pr>, MissingBinding>
    where
        R: ApiResource,
        Input: Send + 'static,
        Output: Send + 'static,
        V: UriVariables,
        Pr: Processor<R, Input, Output, V>,
    {
        self.resolve_concrete::<Pr>(
            resource_name,
            operation,
            BindingRole::Processor,
            Pr::from_registry,
        )
    }

    /// Resolves a registered concrete type `Pr` as an erased [`Processor`], falling back to
    /// [`Processor::from_registry`] when `Pr` was not explicitly registered.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` has not been registered and cannot be constructed from
    /// shared state.
    pub fn resolve_processor<R, Input, Output, V, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedProcessor<R, Input, Output, V>>, MissingBinding>
    where
        R: ApiResource,
        Input: Send + 'static,
        Output: Send + 'static,
        V: UriVariables,
        Pr: Processor<R, Input, Output, V>,
    {
        let arc =
            self.resolve_processor_concrete::<R, Input, Output, V, Pr>(resource_name, operation)?;
        let erased: Arc<dyn ErasedProcessor<R, Input, Output, V>> = arc;
        Ok(erased)
    }

    /// Resolves a processor expecting custom `Input` DTO and returning resource `R`.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` cannot be resolved.
    pub fn resolve_typed_input_processor<R, Input, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedTypedProcessor<R>>, MissingBinding>
    where
        R: ApiResource,
        Input: DeserializeOwned + Send + 'static,
        Pr: Processor<R, Input, R, R::UriVariables>,
    {
        let arc = self.resolve_processor_concrete::<R, Input, R, R::UriVariables, Pr>(
            resource_name,
            operation,
        )?;
        Ok(Arc::new(TypedInputAdapter::<R, Input, Pr>::new(arc)))
    }

    /// Resolves a processor expecting custom `Input` DTO and returning resource `R`, optionally
    /// validating `Input` after deserialization.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` cannot be resolved.
    pub fn resolve_typed_input_processor_with_validator<R, Input, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
        validator: Option<DtoValidator<Input>>,
    ) -> Result<Arc<dyn ErasedTypedProcessor<R>>, MissingBinding>
    where
        R: ApiResource,
        Input: DeserializeOwned + Send + 'static,
        Pr: Processor<R, Input, R, R::UriVariables>,
    {
        let arc = self.resolve_processor_concrete::<R, Input, R, R::UriVariables, Pr>(
            resource_name,
            operation,
        )?;
        Ok(Arc::new(
            TypedInputAdapter::<R, Input, Pr>::new(arc).with_validator(validator),
        ))
    }

    /// Resolves a processor expecting custom `Input` DTO and returning custom `Output` DTO.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` cannot be resolved.
    pub fn resolve_typed_io_processor<R, Input, Output, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedTypedProcessor<R>>, MissingBinding>
    where
        R: ApiResource,
        Input: DeserializeOwned + Send + 'static,
        Output: Serialize + Send + 'static,
        Pr: Processor<R, Input, Output, R::UriVariables>,
    {
        self.resolve_typed_io_processor_with_validator::<R, Input, Output, Pr>(
            resource_name,
            operation,
            None,
        )
    }

    /// Resolves a processor expecting custom `Input` DTO and returning custom `Output` DTO,
    /// optionally validating `Input` after deserialization.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` cannot be resolved.
    pub fn resolve_typed_io_processor_with_validator<R, Input, Output, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
        validator: Option<DtoValidator<Input>>,
    ) -> Result<Arc<dyn ErasedTypedProcessor<R>>, MissingBinding>
    where
        R: ApiResource,
        Input: DeserializeOwned + Send + 'static,
        Output: Serialize + Send + 'static,
        Pr: Processor<R, Input, Output, R::UriVariables>,
    {
        let arc = self.resolve_processor_concrete::<R, Input, Output, R::UriVariables, Pr>(
            resource_name,
            operation,
        )?;
        Ok(Arc::new(
            TypedIoAdapter::<R, Input, Output, Pr>::new(arc).with_validator(validator),
        ))
    }

    /// Resolves a processor accepting standard resource `R` and returning custom `Output` DTO.
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` cannot be resolved.
    pub fn resolve_typed_output_processor<R, Output, Pr>(
        &self,
        resource_name: &'static str,
        operation: &'static OperationMetadata,
    ) -> Result<Arc<dyn ErasedTypedProcessor<R>>, MissingBinding>
    where
        R: ApiResource,
        Output: Serialize + Send + 'static,
        Pr: Processor<R, R, Output, R::UriVariables>,
    {
        let arc = self.resolve_processor_concrete::<R, R, Output, R::UriVariables, Pr>(
            resource_name,
            operation,
        )?;
        Ok(Arc::new(TypedOutputAdapter::<R, Output, Pr>::new(arc)))
    }
}

/// A single resource operation with its resolved, ready-to-call provider/processor handles.
pub enum ResolvedOperation<R: ApiResource> {
    /// `GET /{path}/{id}`
    Get {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `GET /{path}`
    GetCollection {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved collection provider.
        provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `GET /parents/{parent_id}/children`
    SubresourceGetCollection {
        /// Operation metadata (including `uri_variables` and `uri_template`).
        metadata: &'static OperationMetadata,
        /// Resolved subresource collection provider.
        provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `POST /{path}`
    Post {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved processor.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `PUT /{path}/{id}`
    Put {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to persist the replaced resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `PATCH /{path}/{id}`
    Patch {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to persist the merged resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// `DELETE /{path}/{id}`
    Delete {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to remove the resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// Write operation (`POST` / `PUT` / `PATCH`) with custom per-operation `input` and/or
    /// `output` DTO types.
    TypedWrite {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Optional item provider to load `previous_data` (present on `PUT` / `PATCH`).
        provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
        /// Resolved typed processor adapter.
        processor: Arc<dyn ErasedTypedProcessor<R>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
    /// User-defined custom HTTP operation (`custom(name = ..., method = ..., path = ...)`).
    Custom {
        /// Operation metadata (method, URI template, status, security, etc.).
        metadata: &'static OperationMetadata,
        /// Optional item provider (loads item by `{id}` when path contains `{id}`).
        item_provider: Option<Arc<dyn ErasedItemProvider<R, R::UriVariables>>>,
        /// Optional collection provider (used for read-only collection custom `GET` operations).
        collection_provider: Option<Arc<dyn ErasedCollectionProvider<R, ()>>>,
        /// Optional typed processor adapter (invoked on write/action custom operations).
        processor: Option<Arc<dyn ErasedTypedProcessor<R>>>,
        /// Typed Rust security guards.
        guards: OperationGuards<R>,
    },
}

/// All resolved operations for a registered [`ApiResource`].
pub struct ResolvedResourceOperations<R: ApiResource> {
    /// Static resource metadata.
    pub metadata: &'static ResourceMetadata,
    /// Resolved operation bindings ready to be mounted onto an HTTP router.
    pub operations: Vec<ResolvedOperation<R>>,
}

/// Implemented by `#[derive(ApiResource)]` to resolve every operation's declared provider and
/// processor types from a [`StateRegistry`] at startup.
pub trait ResolveOperations: ApiResource {
    /// Resolves all declared operations for `Self`, aggregating all missing registrations.
    ///
    /// # Errors
    ///
    /// Returns every [`MissingBinding`] encountered across all operations on `Self`.
    fn resolve_operations(
        registry: &StateRegistry,
    ) -> Result<ResolvedResourceOperations<Self>, Vec<MissingBinding>>;

    /// Returns compile-time [`OperationDtoSchemas`] bindings for any operations declaring custom
    /// `input` or `output` DTO types.
    fn dto_schemas() -> Vec<OperationDtoSchemas> {
        Vec::new()
    }
}

/// Static metadata entry submitted to `inventory` when the `auto-discovery` feature is enabled.
#[cfg(feature = "auto-discovery")]
#[derive(Debug, Clone, Copy)]
pub struct DiscoveredResourceMeta {
    /// Static metadata for the auto-discovered API resource.
    pub metadata: &'static ResourceMetadata,
}

#[cfg(feature = "auto-discovery")]
inventory::collect!(DiscoveredResourceMeta);

/// Returns an iterator over all [`ResourceMetadata`] descriptors registered via `inventory` when
/// the `auto-discovery` feature is enabled.
#[cfg(feature = "auto-discovery")]
pub fn discovered_resource_metadata() -> impl Iterator<Item = &'static ResourceMetadata> {
    inventory::iter::<DiscoveredResourceMeta>().map(|entry| entry.metadata)
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        CollectionContext, ConstraintViolation, HttpMethod, ItemContext, NoFilterable, NoFilters,
        OperationKind, Page, PaginationConfig, SingleId, StatusCode, ValidateResource, block_on,
    };

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Item {
        id: i32,
        name: String,
    }

    #[derive(Deserialize)]
    struct ItemWrite {
        name: String,
    }

    impl ValidateResource for Item {}

    static ITEM_OP_POST: OperationMetadata = OperationMetadata {
        name: "item_post",
        kind: OperationKind::Post,
        method: HttpMethod::Post,
        uri_template: "/items",
        status_code: StatusCode::CREATED,
        provider_type: None,
        processor_type: Some("ItemProc"),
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

    static ITEM_OP_PATCH: OperationMetadata = OperationMetadata {
        name: "item_patch",
        kind: OperationKind::Patch,
        method: HttpMethod::Patch,
        uri_template: "/items/{id}",
        status_code: StatusCode::OK,
        provider_type: None,
        processor_type: Some("ItemProc"),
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

    impl ApiResource for Item {
        type Id = i32;
        type UriVariables = SingleId<i32>;
        type Filterable = NoFilterable;
        type Filters = NoFilters;
        type ReadDto = Self;
        type WriteDto = ItemWrite;
        type PatchDto = ItemWrite;

        const METADATA: &'static ResourceMetadata = &ResourceMetadata {
            short_name: "Item",
            rust_type_name: "Item",
            base_path: "/items",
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

        fn id(&self) -> &Self::Id {
            &self.id
        }

        fn to_read_dto(&self) -> Self::ReadDto {
            self.clone()
        }

        fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
            Ok(Self {
                id: 1,
                name: dto.name,
            })
        }

        fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
            self.name = dto.name;
            Ok(())
        }

        fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
            self.name = dto.name;
            Ok(())
        }
    }

    #[derive(Clone)]
    struct SharedPrefix(String);

    struct FactoryProvider(String);

    impl ItemProvider<Item, SingleId<i32>> for FactoryProvider {
        fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
            let prefix = registry.resolve_state::<SharedPrefix>()?;
            Ok(Some(Self(prefix.0)))
        }

        fn provide(
            &self,
            ctx: &ItemContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<Item>, ApiError>> + Send {
            let id = *ctx.id();
            std::future::ready(Ok(Some(Item {
                id,
                name: format!("{}-{id}", self.0),
            })))
        }
    }

    impl CollectionProvider<Item, SingleId<i32>> for FactoryProvider {
        fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
            let prefix = registry.resolve_state::<SharedPrefix>()?;
            Ok(Some(Self(prefix.0)))
        }

        fn provide(
            &self,
            ctx: &CollectionContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Page<Item>, ApiError>> + Send {
            std::future::ready(Ok(Page::numbered(
                vec![Item {
                    id: *ctx.uri_variables().id(),
                    name: self.0.clone(),
                }],
                1,
                30,
                1,
            )))
        }
    }

    struct ManualProvider;
    impl ItemProvider<Item, SingleId<i32>> for ManualProvider {
        fn provide(
            &self,
            _ctx: &ItemContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<Item>, ApiError>> + Send {
            std::future::ready(Ok(None))
        }
    }

    #[derive(Deserialize)]
    struct CustomIn {
        label: String,
    }

    #[derive(Serialize)]
    struct CustomOut {
        echoed: String,
    }

    struct TypedProc {
        return_none: bool,
    }

    impl Processor<Item, CustomIn, Item, SingleId<i32>> for TypedProc {
        fn process(
            &self,
            data: CustomIn,
            _ctx: &ProcessContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<Item>, ApiError>> + Send {
            if self.return_none {
                return std::future::ready(Ok(None));
            }
            std::future::ready(Ok(Some(Item {
                id: 7,
                name: data.label,
            })))
        }
    }

    impl Processor<Item, CustomIn, CustomOut, SingleId<i32>> for TypedProc {
        fn process(
            &self,
            data: CustomIn,
            _ctx: &ProcessContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<CustomOut>, ApiError>> + Send {
            if self.return_none {
                return std::future::ready(Ok(None));
            }
            std::future::ready(Ok(Some(CustomOut { echoed: data.label })))
        }
    }

    impl Processor<Item, Item, CustomOut, SingleId<i32>> for TypedProc {
        fn process(
            &self,
            data: Item,
            _ctx: &ProcessContext<Item, SingleId<i32>>,
        ) -> impl std::future::Future<Output = Result<Option<CustomOut>, ApiError>> + Send {
            std::future::ready(Ok(Some(CustomOut { echoed: data.name })))
        }
    }

    #[test]
    fn registry_insert_replace_and_resolve_state() {
        let mut reg = StateRegistry::new();
        reg.insert(1_i32);
        reg.insert(2_i32);
        assert_eq!(*reg.get::<i32>().unwrap(), 2);
        assert_eq!(reg.instance_type_names().len(), 1);

        reg.insert_state(SharedPrefix("v1".into()));
        reg.insert_state(SharedPrefix("v2".into()));
        assert_eq!(reg.resolve_state::<SharedPrefix>().unwrap().0, "v2");
        assert_eq!(reg.state_type_names().len(), 1);
        assert!(reg.resolve_state::<String>().is_err());
    }

    #[test]
    fn registry_resolves_via_factory_and_formats_missing_bindings() {
        let mut reg = StateRegistry::new();

        let err_manual = reg
            .resolve_item_provider::<Item, SingleId<i32>, ManualProvider>("Item", &ITEM_OP_POST)
            .err()
            .unwrap();
        let msg_manual = err_manual.to_string();
        assert!(msg_manual.contains("Item"));
        assert!(msg_manual.contains(".provider(...)"));

        let err_state = reg
            .resolve_item_provider::<Item, SingleId<i32>, FactoryProvider>("Item", &ITEM_OP_POST)
            .err()
            .unwrap();
        assert!(err_state.missing_state.is_some());
        assert!(err_state.to_string().contains(".state(...)"));

        reg.insert_state(SharedPrefix("ok".into()));
        let item_p = reg
            .resolve_item_provider::<Item, SingleId<i32>, FactoryProvider>("Item", &ITEM_OP_POST)
            .unwrap();
        let item_ctx =
            ItemContext::<Item, SingleId<i32>>::new(SingleId::new(5), &ITEM_OP_POST, None);
        let item = block_on(item_p.provide_erased(&item_ctx)).unwrap().unwrap();
        assert_eq!(item.name, "ok-5");

        let sub_p = reg
            .resolve_subresource_collection_provider::<Item, SingleId<i32>, FactoryProvider>(
                "Item",
                &ITEM_OP_POST,
            )
            .unwrap();
        let pagination = crate::PaginationInput::new(1, 30).unwrap();
        let page = block_on(sub_p.provide_subresource(
            &[("id", "9")],
            NoFilters,
            crate::OrderSpec::default(),
            pagination.clone(),
            &ITEM_OP_POST,
            None,
        ))
        .unwrap();
        assert_eq!(page.items[0].id, 9);

        let bad_seg = block_on(sub_p.provide_subresource(
            &[("id", "nope")],
            NoFilters,
            crate::OrderSpec::default(),
            pagination,
            &ITEM_OP_POST,
            None,
        ))
        .unwrap_err();
        assert_eq!(bad_seg.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn typed_adapters_handle_validation_empty_body_none_and_patch() {
        let mut reg = StateRegistry::new();
        reg.insert(TypedProc { return_none: false });

        let fail_validator: DtoValidator<CustomIn> =
            |_| Err(vec![ConstraintViolation::new("label", "too short")]);

        let in_adapter = reg
            .resolve_typed_input_processor_with_validator::<Item, CustomIn, TypedProc>(
                "Item",
                &ITEM_OP_POST,
                Some(fail_validator),
            )
            .unwrap();
        let val_err = block_on(in_adapter.execute_typed(
            br#"{"label":"x"}"#,
            None,
            None,
            &ITEM_OP_POST,
            None,
        ))
        .unwrap_err();
        assert_eq!(val_err.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let bad_json = block_on(in_adapter.execute_typed(b"{bad", None, None, &ITEM_OP_POST, None))
            .unwrap_err();
        assert_eq!(bad_json.status(), StatusCode::BAD_REQUEST);

        let empty_body =
            block_on(in_adapter.execute_typed(b"   ", None, None, &ITEM_OP_POST, None))
                .unwrap_err();
        assert_eq!(empty_body.status(), StatusCode::BAD_REQUEST);

        let custom_io_adapter = reg
            .resolve_typed_io_processor::<Item, CustomIn, CustomOut, TypedProc>(
                "Item",
                &ITEM_OP_POST,
            )
            .unwrap();
        let io_res = block_on(custom_io_adapter.execute_typed(
            br#"{"label":"hi"}"#,
            None,
            None,
            &ITEM_OP_POST,
            None,
        ))
        .unwrap()
        .unwrap();
        match io_res {
            TypedResult::CustomDto(v) => assert_eq!(v["echoed"], "hi"),
            TypedResult::Resource(_) => panic!("expected json"),
        }

        let out_adapter = reg
            .resolve_typed_output_processor::<Item, CustomOut, TypedProc>("Item", &ITEM_OP_PATCH)
            .unwrap();
        let prev = Item {
            id: 3,
            name: "old".into(),
        };
        let patched = block_on(out_adapter.execute_typed(
            br#"{"name":"new"}"#,
            Some(SingleId::new(3)),
            Some(prev),
            &ITEM_OP_PATCH,
            None,
        ))
        .unwrap()
        .unwrap();
        match patched {
            TypedResult::CustomDto(v) => assert_eq!(v["echoed"], "new"),
            TypedResult::Resource(_) => panic!("expected json"),
        }

        reg.insert(TypedProc { return_none: true });
        let none_adapter = reg
            .resolve_typed_input_processor::<Item, CustomIn, TypedProc>("Item", &ITEM_OP_POST)
            .unwrap();
        assert!(
            block_on(none_adapter.execute_typed(
                br#"{"label":"hi"}"#,
                None,
                None,
                &ITEM_OP_POST,
                None,
            ))
            .unwrap()
            .is_none()
        );
    }
}

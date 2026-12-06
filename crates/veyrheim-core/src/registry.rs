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
            match out {
                Some(dto) => {
                    let val = serde_json::to_value(dto).map_err(|err| {
                        ApiError::internal(format!("Failed to serialize custom output DTO: {err}"))
                    })?;
                    Ok(Some(TypedResult::CustomDto(val)))
                }
                None => Ok(None),
            }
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
            match out {
                Some(dto) => {
                    let val = serde_json::to_value(dto).map_err(|err| {
                        ApiError::internal(format!("Failed to serialize custom output DTO: {err}"))
                    })?;
                    Ok(Some(TypedResult::CustomDto(val)))
                }
                None => Ok(None),
            }
        })
    }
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
        if let Some(arc) = self.get::<P>() {
            let erased: Arc<dyn ErasedItemProvider<R, V>> = arc;
            return Ok(erased);
        }
        match P::from_registry(self) {
            Ok(Some(instance)) => {
                let erased: Arc<dyn ErasedItemProvider<R, V>> = Arc::new(instance);
                Ok(erased)
            }
            Ok(None) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::ItemProvider,
                type_name: type_name::<P>(),
                missing_state: None,
            }),
            Err(missing_state) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::ItemProvider,
                type_name: type_name::<P>(),
                missing_state: Some(missing_state),
            }),
        }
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
        if let Some(arc) = self.get::<P>() {
            let erased: Arc<dyn ErasedCollectionProvider<R, V>> = arc;
            return Ok(erased);
        }
        match P::from_registry(self) {
            Ok(Some(instance)) => {
                let erased: Arc<dyn ErasedCollectionProvider<R, V>> = Arc::new(instance);
                Ok(erased)
            }
            Ok(None) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::CollectionProvider,
                type_name: type_name::<P>(),
                missing_state: None,
            }),
            Err(missing_state) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::CollectionProvider,
                type_name: type_name::<P>(),
                missing_state: Some(missing_state),
            }),
        }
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
        let resolved = if let Some(arc) = self.get::<P>() {
            arc
        } else {
            match P::from_registry(self) {
                Ok(Some(instance)) => Arc::new(instance),
                Ok(None) => {
                    return Err(MissingBinding {
                        resource_name,
                        operation,
                        role: BindingRole::CollectionProvider,
                        type_name: type_name::<P>(),
                        missing_state: None,
                    });
                }
                Err(missing_state) => {
                    return Err(MissingBinding {
                        resource_name,
                        operation,
                        role: BindingRole::CollectionProvider,
                        type_name: type_name::<P>(),
                        missing_state: Some(missing_state),
                    });
                }
            }
        };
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
        if let Some(arc) = self.get::<Pr>() {
            return Ok(arc);
        }
        match Pr::from_registry(self) {
            Ok(Some(instance)) => Ok(Arc::new(instance)),
            Ok(None) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::Processor,
                type_name: type_name::<Pr>(),
                missing_state: None,
            }),
            Err(missing_state) => Err(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::Processor,
                type_name: type_name::<Pr>(),
                missing_state: Some(missing_state),
            }),
        }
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

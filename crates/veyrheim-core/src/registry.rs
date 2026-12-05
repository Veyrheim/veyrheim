//! Typed provider and processor instance registry with fail-fast startup resolution.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::{
    ApiResource, CollectionProvider, ErasedCollectionProvider, ErasedItemProvider, ErasedProcessor,
    ErasedSubresourceCollectionProvider, ItemProvider, OperationMetadata, Processor,
    ResourceMetadata, SubresourceCollectionAdapter, UriVariables,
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

/// Diagnostic describing a single unregistered provider or processor discovered at `App::build()`.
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
}

impl fmt::Display for MissingBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

/// Registry storing concrete provider and processor instances keyed by [`TypeId`].
///
/// A single registered struct may satisfy multiple provider/processor traits across one or more
/// operations. At application build time, every operation resolves and clones its `Arc` handles
/// once so HTTP request handling performs zero map lookups.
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
        self.instances.insert(TypeId::of::<T>(), Arc::new(instance));
    }

    /// Looks up a previously registered concrete instance by type.
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.instances
            .get(&TypeId::of::<T>())
            .and_then(|arc| Arc::clone(arc).downcast::<T>().ok())
    }

    /// Resolves a registered concrete type `P` as an erased [`ItemProvider`].
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered.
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
        self.get::<P>()
            .map(|arc| {
                let erased: Arc<dyn ErasedItemProvider<R, V>> = arc;
                erased
            })
            .ok_or(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::ItemProvider,
                type_name: type_name::<P>(),
            })
    }

    /// Resolves a registered concrete type `P` as an erased [`CollectionProvider`].
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered.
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
        self.get::<P>()
            .map(|arc| {
                let erased: Arc<dyn ErasedCollectionProvider<R, V>> = arc;
                erased
            })
            .ok_or(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::CollectionProvider,
                type_name: type_name::<P>(),
            })
    }

    /// Resolves a registered concrete type `P` as an erased subresource [`CollectionProvider`].
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `P` has not been registered.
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
        self.get::<P>()
            .map(|arc| {
                let erased: Arc<dyn ErasedSubresourceCollectionProvider<R>> =
                    Arc::new(SubresourceCollectionAdapter::<R, V, P>::new(arc));
                erased
            })
            .ok_or(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::CollectionProvider,
                type_name: type_name::<P>(),
            })
    }

    /// Resolves a registered concrete type `Pr` as an erased [`Processor`].
    ///
    /// # Errors
    ///
    /// Returns [`MissingBinding`] if `Pr` has not been registered.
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
        self.get::<Pr>()
            .map(|arc| {
                let erased: Arc<dyn ErasedProcessor<R, Input, Output, V>> = arc;
                erased
            })
            .ok_or(MissingBinding {
                resource_name,
                operation,
                role: BindingRole::Processor,
                type_name: type_name::<Pr>(),
            })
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
    },
    /// `GET /{path}`
    GetCollection {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved collection provider.
        provider: Arc<dyn ErasedCollectionProvider<R, ()>>,
    },
    /// `GET /parents/{parent_id}/children`
    SubresourceGetCollection {
        /// Operation metadata (including `uri_variables` and `uri_template`).
        metadata: &'static OperationMetadata,
        /// Resolved subresource collection provider.
        provider: Arc<dyn ErasedSubresourceCollectionProvider<R>>,
    },
    /// `POST /{path}`
    Post {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved processor.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    },
    /// `PUT /{path}/{id}`
    Put {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to persist the replaced resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    },
    /// `PATCH /{path}/{id}`
    Patch {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to persist the merged resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
    },
    /// `DELETE /{path}/{id}`
    Delete {
        /// Operation metadata.
        metadata: &'static OperationMetadata,
        /// Resolved item provider to load `previous_data`.
        provider: Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
        /// Resolved processor to remove the resource.
        processor: Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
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
}

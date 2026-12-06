//! Runtime provider and processor decoration registry (`App::decorate_*`).
//!
//! Allows wrapping resolved [`ErasedItemProvider`], [`ErasedCollectionProvider`], and
//! [`ErasedProcessor`] handles at `App::build()` time without modifying `#[derive(ApiResource)]`
//! resource declarations.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

use veyrheim_core::{
    ApiResource, ErasedCollectionProvider, ErasedItemProvider, ErasedProcessor, ResolvedOperation,
    ResolvedResourceOperations,
};

type ItemDecoratorFn<R> = Box<
    dyn Fn(
            Arc<dyn ErasedItemProvider<R, <R as ApiResource>::UriVariables>>,
        ) -> Arc<dyn ErasedItemProvider<R, <R as ApiResource>::UriVariables>>
        + Send
        + Sync,
>;

type CollectionDecoratorFn<R> = Box<
    dyn Fn(Arc<dyn ErasedCollectionProvider<R, ()>>) -> Arc<dyn ErasedCollectionProvider<R, ()>>
        + Send
        + Sync,
>;

type ProcessorDecoratorFn<R> = Box<
    dyn Fn(
            Arc<dyn ErasedProcessor<R, R, R, <R as ApiResource>::UriVariables>>,
        ) -> Arc<dyn ErasedProcessor<R, R, R, <R as ApiResource>::UriVariables>>
        + Send
        + Sync,
>;

struct ResourceDecorators<R: ApiResource> {
    item_providers: Vec<ItemDecoratorFn<R>>,
    collection_providers: Vec<CollectionDecoratorFn<R>>,
    processors: Vec<ProcessorDecoratorFn<R>>,
}

impl<R: ApiResource> Default for ResourceDecorators<R> {
    fn default() -> Self {
        Self {
            item_providers: Vec::new(),
            collection_providers: Vec::new(),
            processors: Vec::new(),
        }
    }
}

/// Type-indexed registry of per-resource provider and processor decorators applied once at
/// `App::build()`.
#[derive(Default)]
pub struct DecoratorRegistry {
    per_resource: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl DecoratorRegistry {
    /// Creates an empty [`DecoratorRegistry`].
    pub fn new() -> Self {
        Self::default()
    }

    fn entry_mut<R: ApiResource>(&mut self) -> &mut ResourceDecorators<R> {
        let boxed = self
            .per_resource
            .entry(TypeId::of::<R>())
            .or_insert_with(|| Box::new(ResourceDecorators::<R>::default()));
        boxed
            .downcast_mut::<ResourceDecorators<R>>()
            .expect("type-matched ResourceDecorators")
    }

    /// Registers an [`ErasedItemProvider`] decorator for resource `R`.
    pub fn add_item_provider<R, F>(&mut self, decorator: F)
    where
        R: ApiResource,
        F: Fn(
                Arc<dyn ErasedItemProvider<R, R::UriVariables>>,
            ) -> Arc<dyn ErasedItemProvider<R, R::UriVariables>>
            + Send
            + Sync
            + 'static,
    {
        self.entry_mut::<R>()
            .item_providers
            .push(Box::new(decorator));
    }

    /// Registers an [`ErasedCollectionProvider`] decorator for resource `R`.
    pub fn add_collection_provider<R, F>(&mut self, decorator: F)
    where
        R: ApiResource,
        F: Fn(Arc<dyn ErasedCollectionProvider<R, ()>>) -> Arc<dyn ErasedCollectionProvider<R, ()>>
            + Send
            + Sync
            + 'static,
    {
        self.entry_mut::<R>()
            .collection_providers
            .push(Box::new(decorator));
    }

    /// Registers an [`ErasedProcessor`] decorator for resource `R`.
    pub fn add_processor<R, F>(&mut self, decorator: F)
    where
        R: ApiResource,
        F: Fn(
                Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>,
            ) -> Arc<dyn ErasedProcessor<R, R, R, R::UriVariables>>
            + Send
            + Sync
            + 'static,
    {
        self.entry_mut::<R>().processors.push(Box::new(decorator));
    }

    /// Applies all registered decorators for `R` onto every matching handle in `resolved`.
    pub fn apply<R: ApiResource>(&self, resolved: &mut ResolvedResourceOperations<R>) {
        let Some(entry) = self
            .per_resource
            .get(&TypeId::of::<R>())
            .and_then(|b| b.downcast_ref::<ResourceDecorators<R>>())
        else {
            return;
        };

        for op in &mut resolved.operations {
            match op {
                ResolvedOperation::Get { provider, .. } => {
                    wrap_with(provider, &entry.item_providers);
                }
                ResolvedOperation::GetCollection { provider, .. } => {
                    wrap_with(provider, &entry.collection_providers);
                }
                ResolvedOperation::Post { processor, .. } => {
                    wrap_with(processor, &entry.processors);
                }
                ResolvedOperation::Put {
                    provider,
                    processor,
                    ..
                }
                | ResolvedOperation::Patch {
                    provider,
                    processor,
                    ..
                }
                | ResolvedOperation::Delete {
                    provider,
                    processor,
                    ..
                } => {
                    wrap_with(provider, &entry.item_providers);
                    wrap_with(processor, &entry.processors);
                }
                ResolvedOperation::TypedWrite { provider, .. } => {
                    if let Some(p) = provider {
                        wrap_with(p, &entry.item_providers);
                    }
                }
                ResolvedOperation::Custom {
                    item_provider,
                    collection_provider,
                    ..
                } => {
                    if let Some(p) = item_provider {
                        wrap_with(p, &entry.item_providers);
                    }
                    if let Some(c) = collection_provider {
                        wrap_with(c, &entry.collection_providers);
                    }
                }
                ResolvedOperation::SubresourceGetCollection { .. } => {}
            }
        }
    }
}

fn wrap_with<T: Clone>(slot: &mut T, decorators: &[Box<dyn Fn(T) -> T + Send + Sync>]) {
    for decorate in decorators {
        *slot = decorate(slot.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_with_applies_decorators_in_registration_order() {
        let mut value = String::from("base");
        let decorators: Vec<Box<dyn Fn(String) -> String + Send + Sync>> = vec![
            Box::new(|inner| format!("first({inner})")),
            Box::new(|inner| format!("second({inner})")),
        ];
        wrap_with(&mut value, &decorators);
        assert_eq!(value, "second(first(base))");
    }

    #[test]
    fn wrap_with_empty_decorators_leaves_value_unchanged() {
        let mut value = 42_u32;
        let decorators: Vec<Box<dyn Fn(u32) -> u32 + Send + Sync>> = Vec::new();
        wrap_with(&mut value, &decorators);
        assert_eq!(value, 42);
    }

    #[test]
    fn empty_registry_constructs_cleanly() {
        let registry = DecoratorRegistry::new();
        assert!(registry.per_resource.is_empty());
    }
}

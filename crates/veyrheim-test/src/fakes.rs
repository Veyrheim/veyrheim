//! Generic in-memory provider and processor fakes for fast, database-free unit and integration
//! tests.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use veyrheim_core::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, HttpMethod, ItemContext,
    ItemProvider, Page, ProcessContext, Processor, ResourceId, SingleId, Uuid,
};

type AssignIdFn<R> = Arc<dyn Fn(&mut R) + Send + Sync>;

/// Generic in-memory fake implementing [`ItemProvider`], [`CollectionProvider`], and [`Processor`]
/// for any [`ApiResource`] whose identifier implements `Ord`.
///
/// Register once via `App::provider(store)` — it satisfies `GET`, `GetCollection`, `POST`, `PUT`,
/// `PATCH`, and `DELETE` without needing a database.
pub struct InMemoryStore<R: ApiResource> {
    items: Arc<Mutex<BTreeMap<R::Id, R>>>,
    assign_id: AssignIdFn<R>,
}

impl<R: ApiResource> Clone for InMemoryStore<R> {
    fn clone(&self) -> Self {
        Self {
            items: Arc::clone(&self.items),
            assign_id: Arc::clone(&self.assign_id),
        }
    }
}

impl<R> InMemoryStore<R>
where
    R: ApiResource,
    R::Id: Ord,
{
    /// Creates an empty [`InMemoryStore`] using `assign_id` to populate a fresh identifier on
    /// `POST` creation.
    pub fn new<F>(assign_id: F) -> Self
    where
        F: Fn(&mut R) + Send + Sync + 'static,
    {
        Self {
            items: Arc::new(Mutex::new(BTreeMap::new())),
            assign_id: Arc::new(assign_id),
        }
    }

    /// Creates an [`InMemoryStore`] for resources with [`Uuid`] primary keys, automatically
    /// assigning a fresh UUID v7 on `POST`.
    pub fn with_uuid_v7<F>(set_id: F) -> Self
    where
        F: Fn(&mut R, Uuid) + Send + Sync + 'static,
    {
        Self::new(move |item| set_id(item, Uuid::now_v7()))
    }

    /// Creates an [`InMemoryStore`] for resources with sequential `i32` primary keys starting at
    /// `1`.
    pub fn with_sequential_i32<F>(set_id: F) -> Self
    where
        F: Fn(&mut R, i32) + Send + Sync + 'static,
    {
        let counter = AtomicI32::new(1);
        Self::new(move |item| {
            let next = counter.fetch_add(1, Ordering::Relaxed);
            set_id(item, next);
        })
    }

    /// Inserts initial fixture items into the store (builder-style).
    #[must_use]
    pub fn seed<I: IntoIterator<Item = R>>(self, items: I) -> Self {
        {
            let mut guard = self.items.lock().unwrap_or_else(PoisonError::into_inner);
            for item in items {
                guard.insert(item.id().clone(), item);
            }
        }
        self
    }

    /// Inserts or replaces a single item in the store.
    pub fn insert(&self, item: R) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(item.id().clone(), item);
    }

    /// Removes and returns the item with identifier `id`, if present.
    pub fn remove(&self, id: &R::Id) -> Option<R> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id)
    }

    /// Removes all items from the store.
    pub fn clear(&self) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Returns a snapshot of all stored items sorted by identifier.
    pub fn all(&self) -> Vec<R> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    /// Returns the number of stored items.
    pub fn len(&self) -> usize {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Returns `true` when the store contains no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Looks up a single item by `id`.
    pub fn get(&self, id: &R::Id) -> Option<R> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }
}

impl<R, Id> ItemProvider<R, SingleId<Id>> for InMemoryStore<R>
where
    R: ApiResource<Id = Id, UriVariables = SingleId<Id>>,
    Id: ResourceId + Ord,
{
    fn provide(
        &self,
        ctx: &ItemContext<R, SingleId<Id>>,
    ) -> impl Future<Output = Result<Option<R>, ApiError>> + Send {
        std::future::ready(Ok(self.get(ctx.id())))
    }
}

impl<R> CollectionProvider<R, ()> for InMemoryStore<R>
where
    R: ApiResource,
    R::Id: Ord,
{
    fn provide(
        &self,
        ctx: &CollectionContext<R, ()>,
    ) -> impl Future<Output = Result<Page<R>, ApiError>> + Send {
        let guard = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        let total = guard.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let page_items: Vec<R> = guard.values().skip(offset).take(limit).cloned().collect();
        let page = if ctx.pagination().is_partial() {
            let has_next = (offset as u64 + page_items.len() as u64) < total;
            Page::partial(
                page_items,
                ctx.pagination().page(),
                ctx.pagination().items_per_page(),
                has_next,
            )
        } else {
            Page::numbered(
                page_items,
                ctx.pagination().page(),
                ctx.pagination().items_per_page(),
                total,
            )
        };
        std::future::ready(Ok(page))
    }
}

impl<R, Id> Processor<R, R, R, SingleId<Id>> for InMemoryStore<R>
where
    R: ApiResource<Id = Id, UriVariables = SingleId<Id>>,
    Id: ResourceId + Ord,
{
    fn process(
        &self,
        mut data: R,
        ctx: &ProcessContext<R, SingleId<Id>>,
    ) -> impl Future<Output = Result<Option<R>, ApiError>> + Send {
        let mut guard = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        if ctx.operation().method == HttpMethod::Delete {
            guard.remove(data.id());
            return std::future::ready(Ok(None));
        }
        if ctx.previous_data().is_none() {
            (self.assign_id)(&mut data);
        }
        guard.insert(data.id().clone(), data.clone());
        std::future::ready(Ok(Some(data)))
    }
}

/// Read-only in-memory fake serving a fixed list of items for both [`ItemProvider`] and
/// [`CollectionProvider`] operations.
#[derive(Clone, Debug)]
pub struct StaticFixtureProvider<R: ApiResource> {
    items: Arc<Vec<R>>,
}

impl<R: ApiResource> StaticFixtureProvider<R> {
    /// Creates a read-only fixture provider backed by `items`.
    pub fn new(items: impl Into<Vec<R>>) -> Self {
        Self {
            items: Arc::new(items.into()),
        }
    }

    /// Returns the slice of fixture items.
    pub fn items(&self) -> &[R] {
        &self.items
    }
}

impl<R, Id> ItemProvider<R, SingleId<Id>> for StaticFixtureProvider<R>
where
    R: ApiResource<Id = Id, UriVariables = SingleId<Id>>,
    Id: ResourceId + PartialEq,
{
    fn provide(
        &self,
        ctx: &ItemContext<R, SingleId<Id>>,
    ) -> impl Future<Output = Result<Option<R>, ApiError>> + Send {
        let found = self
            .items
            .iter()
            .find(|item| item.id() == ctx.id())
            .cloned();
        std::future::ready(Ok(found))
    }
}

impl<R: ApiResource> CollectionProvider<R, ()> for StaticFixtureProvider<R> {
    fn provide(
        &self,
        ctx: &CollectionContext<R, ()>,
    ) -> impl Future<Output = Result<Page<R>, ApiError>> + Send {
        let total = self.items.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let page_items: Vec<R> = self
            .items
            .iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();
        std::future::ready(Ok(Page::numbered(
            page_items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

//! Built-in support for read-only Rust `enum` API resources (`GET /{path}` and `GET /{path}/{id}`).

use std::future::Future;
use std::marker::PhantomData;

use crate::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    SingleId, StateRegistry,
};

/// Contract implemented automatically by `#[derive(ApiResource)]` on unit-variant Rust `enum`s.
pub trait EnumVariantResource:
    ApiResource<UriVariables = SingleId<String>> + Copy + Eq + 'static
{
    /// Returns every variant in declaration order.
    fn all_variants() -> &'static [Self];

    /// Returns the URL-safe lowercase slug for this variant (for example `"in_progress"`).
    fn slug(self) -> &'static str;

    /// Parses a URL slug back into a variant, or `None` if unknown.
    fn from_slug(slug: &str) -> Option<Self>;

    /// Returns the human-readable variant name (for example `"InProgress"`).
    fn label(self) -> &'static str;
}

/// Zero-config [`ItemProvider`] automatically serving `GET /{path}/{id}` for any
/// [`EnumVariantResource`].
pub struct EnumItemProvider<E>(PhantomData<fn() -> E>);

impl<E> Default for EnumItemProvider<E> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<E: EnumVariantResource> ItemProvider<E, SingleId<String>> for EnumItemProvider<E> {
    fn provide(
        &self,
        ctx: &ItemContext<E, SingleId<String>>,
    ) -> impl Future<Output = Result<Option<E>, ApiError>> + Send {
        std::future::ready(Ok(E::from_slug(ctx.id())))
    }

    fn from_registry(_registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::default()))
    }
}

/// Zero-config [`CollectionProvider`] automatically serving `GET /{path}` for any
/// [`EnumVariantResource`].
pub struct EnumCollectionProvider<E>(PhantomData<fn() -> E>);

impl<E> Default for EnumCollectionProvider<E> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<E: EnumVariantResource> CollectionProvider<E, ()> for EnumCollectionProvider<E> {
    fn provide(
        &self,
        ctx: &CollectionContext<E, ()>,
    ) -> impl Future<Output = Result<Page<E>, ApiError>> + Send {
        let all = E::all_variants();
        let total = all.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let items = all.iter().skip(offset).take(limit).copied().collect();
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }

    fn from_registry(_registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::default()))
    }
}

//! Built-in support for read-only Rust `enum` API resources (`GET /{path}` and `GET /{path}/{id}`).

use std::future::Future;
use std::marker::PhantomData;

use crate::core::{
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

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::core::{
        HttpMethod, NoFilterable, NoFilters, OperationKind, OperationMetadata, PaginationConfig,
        PaginationInput, ResourceMetadata, StatusCode, ValidateResource, block_on,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    enum Status {
        Draft,
        Published,
        Archived,
    }

    impl ValidateResource for Status {}

    impl ApiResource for Status {
        type Id = String;
        type UriVariables = SingleId<String>;
        type Filterable = NoFilterable;
        type Filters = NoFilters;
        type ReadDto = Self;
        type WriteDto = Self;
        type PatchDto = Self;

        const METADATA: &'static ResourceMetadata = &ResourceMetadata {
            short_name: "Status",
            rust_type_name: "Status",
            base_path: "/statuses",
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
            unreachable!()
        }

        fn to_read_dto(&self) -> Self::ReadDto {
            *self
        }

        fn from_write_dto(dto: Self::WriteDto) -> Result<Self, ApiError> {
            Ok(dto)
        }

        fn apply_write_dto(&mut self, dto: Self::WriteDto) -> Result<(), ApiError> {
            *self = dto;
            Ok(())
        }

        fn apply_patch_dto(&mut self, dto: Self::PatchDto) -> Result<(), ApiError> {
            *self = dto;
            Ok(())
        }
    }

    impl EnumVariantResource for Status {
        fn all_variants() -> &'static [Self] {
            &[Self::Draft, Self::Published, Self::Archived]
        }

        fn slug(self) -> &'static str {
            match self {
                Self::Draft => "draft",
                Self::Published => "published",
                Self::Archived => "archived",
            }
        }

        fn from_slug(slug: &str) -> Option<Self> {
            match slug {
                "draft" => Some(Self::Draft),
                "published" => Some(Self::Published),
                "archived" => Some(Self::Archived),
                _ => None,
            }
        }

        fn label(self) -> &'static str {
            match self {
                Self::Draft => "Draft",
                Self::Published => "Published",
                Self::Archived => "Archived",
            }
        }
    }

    #[test]
    fn enum_item_and_collection_providers_serve_variants_and_paginate() {
        static OP: OperationMetadata = OperationMetadata {
            name: "status_get",
            kind: OperationKind::Get,
            method: HttpMethod::Get,
            uri_template: "/statuses/{id}",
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

        let reg = StateRegistry::new();
        let item_provider = EnumItemProvider::<Status>::from_registry(&reg)
            .unwrap()
            .unwrap();
        let found = block_on(item_provider.provide(&ItemContext::new(
            SingleId::new("published".into()),
            &OP,
            None,
        )))
        .unwrap();
        assert_eq!(found, Some(Status::Published));

        let missing = block_on(item_provider.provide(&ItemContext::new(
            SingleId::new("unknown".into()),
            &OP,
            None,
        )))
        .unwrap();
        assert_eq!(missing, None);

        let col_provider = EnumCollectionProvider::<Status>::from_registry(&reg)
            .unwrap()
            .unwrap();
        let pagination = PaginationInput::new(2, 2).unwrap();
        let ctx = CollectionContext::<Status, ()>::new((), pagination, &OP, None);
        let page = block_on(col_provider.provide(&ctx)).unwrap();
        assert_eq!(page.total_items(), Some(3));
        assert_eq!(page.items, vec![Status::Archived]);

        for (variant, expected_slug, expected_label) in [
            (Status::Draft, "draft", "Draft"),
            (Status::Published, "published", "Published"),
            (Status::Archived, "archived", "Archived"),
        ] {
            assert_eq!(variant.slug(), expected_slug);
            assert_eq!(variant.label(), expected_label);
            assert_eq!(Status::from_slug(expected_slug), Some(variant));
            assert_eq!(variant.to_read_dto(), variant);
            let mut copy = Status::from_write_dto(variant).unwrap();
            copy.apply_write_dto(Status::Published).unwrap();
            assert_eq!(copy, Status::Published);
            copy.apply_patch_dto(Status::Draft).unwrap();
            assert_eq!(copy, Status::Draft);
        }
    }
}

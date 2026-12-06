//! End-to-end SQLite tests for `OrmProvider`, `OrmProcessor`, `connect`, and unique constraints.

#![cfg(feature = "orm")]

use sea_orm::ActiveValue::Set;
use sea_orm::{ConnectionTrait, Schema};
use uuid::Uuid;
use veyrheim::core::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, HttpMethod, ItemContext,
    ItemProvider, NoFilterable, NoFilters, OperationKind, OperationMetadata, PaginationConfig,
    PaginationInput, ProcessContext, Processor, ResourceMetadata, SingleId, StateRegistry,
    StatusCode, ValidateResource,
};
use veyrheim::orm::{
    OrmCollectionProvider, OrmCreateProcessor, OrmDeleteProcessor, OrmItemProvider,
    OrmMutableResource, OrmProcessor, OrmProvider, OrmResource, OrmUpdateProcessor, connect,
};

mod tag_entity {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "orm_tags")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,
        #[sea_orm(unique)]
        pub slug: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Debug, Clone)]
struct TagResource {
    id: Uuid,
    slug: String,
}

impl ValidateResource for TagResource {}

const TAG_META: ResourceMetadata = ResourceMetadata {
    short_name: "Tag",
    rust_type_name: "TagResource",
    base_path: "/tags",
    jsonld_types: &["Tag"],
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

impl ApiResource for TagResource {
    type Id = Uuid;
    type UriVariables = SingleId<Uuid>;
    type Filterable = NoFilterable;
    type Filters = NoFilters;
    type ReadDto = ();
    type WriteDto = ();
    type PatchDto = ();

    const METADATA: &'static ResourceMetadata = &TAG_META;

    fn id(&self) -> &Self::Id {
        &self.id
    }

    fn to_read_dto(&self) -> Self::ReadDto {}

    fn from_write_dto((): Self::WriteDto) -> Result<Self, ApiError> {
        Ok(Self {
            id: Uuid::now_v7(),
            slug: String::new(),
        })
    }

    fn apply_write_dto(&mut self, (): Self::WriteDto) -> Result<(), ApiError> {
        Ok(())
    }

    fn apply_patch_dto(&mut self, (): Self::PatchDto) -> Result<(), ApiError> {
        Ok(())
    }
}

impl OrmResource for TagResource {
    type Entity = tag_entity::Entity;
    type FilterColumn = tag_entity::Column;

    fn column(prop: NoFilterable) -> tag_entity::Column {
        match prop {}
    }

    fn from_model(model: tag_entity::Model) -> Self {
        Self {
            id: model.id,
            slug: model.slug,
        }
    }
}

impl OrmMutableResource for TagResource {
    fn into_create_model(self) -> Result<tag_entity::ActiveModel, ApiError> {
        Ok(tag_entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            slug: Set(self.slug),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<tag_entity::ActiveModel, ApiError> {
        Ok(tag_entity::ActiveModel {
            id: Set(id),
            slug: Set(self.slug),
        })
    }
}

const fn op_meta(name: &'static str, kind: OperationKind, method: HttpMethod) -> OperationMetadata {
    OperationMetadata {
        name,
        kind,
        method,
        uri_template: "/tags",
        status_code: StatusCode::OK,
        provider_type: None,
        processor_type: None,
        summary: None,
        description: None,
        tag: None,
        deprecated: false,
        deprecation_reason: None,
        sunset: None,
        validation_groups: &["Default"],
        normalization_groups: &[],
        denormalization_groups: &[],
        uri_variables: &[],
        is_subresource: false,
        security: None,
        security_post_denormalize: None,
        security_message: None,
        has_security_fn: false,
        messenger: false,
        cache_headers: None,
    }
}

static POST_OP: OperationMetadata = op_meta("post_tag", OperationKind::Post, HttpMethod::Post);
static GET_OP: OperationMetadata = op_meta("get_tag", OperationKind::Get, HttpMethod::Get);
static LIST_OP: OperationMetadata =
    op_meta("list_tag", OperationKind::GetCollection, HttpMethod::Get);
static PATCH_OP: OperationMetadata = op_meta("patch_tag", OperationKind::Patch, HttpMethod::Patch);
static DEL_OP: OperationMetadata = op_meta("del_tag", OperationKind::Delete, HttpMethod::Delete);

#[tokio::test]
async fn orm_provider_and_processor_crud_and_unique_conflict_on_sqlite() {
    let db_path = std::env::temp_dir().join(format!("veyrheim_orm_res_{}.sqlite", Uuid::now_v7()));
    let url = format!("sqlite://{}", db_path.display());
    let db = connect(&url).await.expect("connect sqlite");
    let schema = Schema::new(db.get_database_backend());
    db.execute(&schema.create_table_from_entity(tag_entity::Entity))
        .await
        .expect("create table");

    let mut registry = StateRegistry::new();
    registry.insert_state(db.clone());
    let provider =
        <OrmProvider<TagResource> as ItemProvider<TagResource, SingleId<Uuid>>>::from_registry(
            &registry,
        )
        .unwrap()
        .unwrap();
    let processor = OrmProcessor::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();

    let tag = |id, slug: &str| TagResource {
        id,
        slug: slug.to_owned(),
    };
    let post_ctx = ProcessContext::<TagResource>::new(None, None, &POST_OP, None);
    let created = processor
        .process(tag(Uuid::nil(), "wool"), &post_ctx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(created.slug, "wool");

    let dup_err = processor
        .process(tag(Uuid::nil(), "wool"), &post_ctx)
        .await
        .unwrap_err();
    assert_eq!(dup_err.status(), StatusCode::CONFLICT);

    let item_ctx = ItemContext::<TagResource>::new(SingleId::new(created.id), &GET_OP, None);
    let fetched = ItemProvider::provide(&provider, &item_ctx)
        .await
        .expect("fetch item")
        .expect("tag exists");
    assert_eq!(fetched.slug, "wool");

    let col_ctx = CollectionContext::<TagResource>::new(
        (),
        PaginationInput::from_query_params(
            &veyrheim::core::QueryParams::default(),
            PaginationConfig::DEFAULT,
        )
        .unwrap(),
        &LIST_OP,
        None,
    );
    let page = CollectionProvider::provide(&provider, &col_ctx)
        .await
        .expect("list tags");
    assert_eq!(page.items.len(), 1);

    let patch_ctx = ProcessContext::<TagResource>::new(
        Some(SingleId::new(created.id)),
        Some(fetched),
        &PATCH_OP,
        None,
    );
    let updated = processor
        .process(
            TagResource {
                id: created.id,
                slug: "merino-wool".to_owned(),
            },
            &patch_ctx,
        )
        .await
        .expect("update tag")
        .expect("updated tag");
    assert_eq!(updated.slug, "merino-wool");

    let del_ctx = ProcessContext::<TagResource>::new(
        Some(SingleId::new(created.id)),
        Some(updated.clone()),
        &DEL_OP,
        None,
    );
    assert!(
        processor
            .process(updated, &del_ctx)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        ItemProvider::provide(&provider, &item_ctx)
            .await
            .unwrap()
            .is_none()
    );

    let get_proc_ctx = ProcessContext::<TagResource>::new(None, None, &GET_OP, None);
    let unsupported_err = processor
        .process(tag(Uuid::nil(), "ignored"), &get_proc_ctx)
        .await
        .expect_err("GET is unsupported on OrmProcessor");
    assert_eq!(unsupported_err.status(), StatusCode::INTERNAL_SERVER_ERROR);

    drop(db);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn single_operation_orm_providers_and_processors_work_via_registry() {
    let db_path =
        std::env::temp_dir().join(format!("veyrheim_orm_single_{}.sqlite", Uuid::now_v7()));
    let url = format!("sqlite://{}", db_path.display());
    let db = connect(&url).await.expect("connect sqlite");
    let schema = Schema::new(db.get_database_backend());
    db.execute(&schema.create_table_from_entity(tag_entity::Entity))
        .await
        .expect("create table");

    let mut registry = StateRegistry::new();
    registry.insert_state(db.clone());

    let item_provider = OrmItemProvider::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();
    let col_provider = OrmCollectionProvider::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();
    let create_proc = OrmCreateProcessor::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();
    let update_proc = OrmUpdateProcessor::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();
    let delete_proc = OrmDeleteProcessor::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();

    let post_ctx = ProcessContext::<TagResource>::new(None, None, &POST_OP, None);
    let created = create_proc
        .process(
            TagResource {
                id: Uuid::nil(),
                slug: "linen".to_owned(),
            },
            &post_ctx,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(created.slug, "linen");

    let item_ctx = ItemContext::<TagResource>::new(SingleId::new(created.id), &GET_OP, None);
    let fetched = item_provider.provide(&item_ctx).await.unwrap().unwrap();
    assert_eq!(fetched.slug, "linen");

    let col_ctx = CollectionContext::<TagResource>::new(
        (),
        PaginationInput::from_query_params(
            &veyrheim::core::QueryParams::default(),
            PaginationConfig::DEFAULT,
        )
        .unwrap(),
        &LIST_OP,
        None,
    );
    let page = col_provider.provide(&col_ctx).await.unwrap();
    assert_eq!(page.items.len(), 1);

    let patch_ctx_no_prev =
        ProcessContext::<TagResource>::new(Some(SingleId::new(created.id)), None, &PATCH_OP, None);
    let updated = update_proc
        .process(
            TagResource {
                id: created.id,
                slug: "flax-linen".to_owned(),
            },
            &patch_ctx_no_prev,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.slug, "flax-linen");

    let combined_proc = OrmProcessor::<TagResource>::from_registry(&registry)
        .unwrap()
        .unwrap();
    let updated_again = combined_proc
        .process(
            TagResource {
                id: created.id,
                slug: "organic-linen".to_owned(),
            },
            &patch_ctx_no_prev,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated_again.slug, "organic-linen");

    let del_ctx = ProcessContext::<TagResource>::new(
        Some(SingleId::new(created.id)),
        Some(updated_again.clone()),
        &DEL_OP,
        None,
    );
    assert!(
        delete_proc
            .process(updated_again, &del_ctx)
            .await
            .unwrap()
            .is_none()
    );
    assert!(item_provider.provide(&item_ctx).await.unwrap().is_none());

    drop(db);
    let _ = std::fs::remove_file(&db_path);
}

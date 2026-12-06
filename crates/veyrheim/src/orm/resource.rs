//! Explicit, zero-boilerplate generic `SeaORM` providers and processors backed by [`OrmResource`]
//! and [`OrmMutableResource`].
//!
//! Keeps `#[derive(ApiResource)]` structs 100% free of persistence attributes while eliminating
//! repetitive single-item, collection, create, update, and delete boilerplate across CRUD slices.

use std::marker::PhantomData;

use crate::core::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider,
    OperationKind, Page, ProcessContext, Processor, SingleId, StateRegistry,
};
use sea_orm::{
    ActiveModelBehavior, ActiveModelTrait, DatabaseConnection, EntityTrait, IntoActiveModel,
    IntoSimpleExpr, PrimaryKeyTrait, Select,
};

use crate::orm::{OrmQueryExt, OrmResultExt, paginate};

/// Explicit mapping contract connecting a pure [`ApiResource`] contract to its `SeaORM`
/// [`EntityTrait`] inside a resource's `mapper` module.
pub trait OrmResource: ApiResource {
    /// Backing `SeaORM` entity.
    type Entity: EntityTrait;
    /// Column or expression type returned by [`OrmResource::column`].
    type FilterColumn: IntoSimpleExpr;

    /// Exhaustive compile-time mapping from [`ApiResource::Filterable`] to ORM columns.
    fn column(prop: Self::Filterable) -> Self::FilterColumn;

    /// Maps an ORM entity model into this pure API resource.
    fn from_model(model: <Self::Entity as EntityTrait>::Model) -> Self;

    /// Base `Select` query used by [`OrmCollectionProvider`] and [`OrmProvider`] for collection
    /// reads (`GET /collection`).
    ///
    /// Override to attach joins, default scopes, or collection-level ownership filters.
    ///
    /// **Security note:** This hook applies only to collection queries. Single-item reads
    /// (`GET /{id}`, `PUT /{id}`, `PATCH /{id}`, `DELETE /{id}`) load by primary key via
    /// `Entity::find_by_id` and do not call `base_query`. Enforce item-level access control with
    /// operation `security` expressions and a `Voter`, or provide a custom `ItemProvider`.
    fn base_query(_ctx: &CollectionContext<Self>) -> Select<Self::Entity> {
        Self::Entity::find()
    }
}

/// Explicit write-mapping contract enabling [`OrmCreateProcessor`], [`OrmUpdateProcessor`],
/// [`OrmDeleteProcessor`], and [`OrmProcessor`].
pub trait OrmMutableResource: OrmResource {
    /// Converts a validated resource payload into a `SeaORM` `ActiveModel` for `POST` insertion.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if any IRI or domain conversion fails.
    fn into_create_model(self) -> Result<<Self::Entity as EntityTrait>::ActiveModel, ApiError>;

    /// Converts a validated resource payload and existing `id` into a `SeaORM` `ActiveModel` for
    /// `PUT` or `PATCH` updates.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if any IRI or domain conversion fails.
    fn into_update_model(
        self,
        id: Self::Id,
    ) -> Result<<Self::Entity as EntityTrait>::ActiveModel, ApiError>;
}

async fn provide_item<R>(
    db: &DatabaseConnection,
    ctx: &ItemContext<R, SingleId<R::Id>>,
) -> Result<Option<R>, ApiError>
where
    R: OrmResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
{
    let row = R::Entity::find_by_id(ctx.id().clone().into())
        .one(db)
        .await
        .into_api_error()?;
    Ok(row.map(R::from_model))
}

async fn provide_collection<R>(
    db: &DatabaseConnection,
    ctx: &CollectionContext<R, ()>,
) -> Result<Page<R>, ApiError>
where
    R: OrmResource,
    <R::Entity as EntityTrait>::Model: Sync,
{
    let query = R::base_query(ctx)
        .apply_filters(ctx.filters(), R::column)
        .apply_order(ctx.order(), R::column);
    paginate(query, ctx.pagination(), db, R::from_model).await
}

async fn process_create<R>(db: &DatabaseConnection, data: R) -> Result<Option<R>, ApiError>
where
    R: OrmMutableResource,
    <R::Entity as EntityTrait>::ActiveModel:
        ActiveModelTrait<Entity = R::Entity> + ActiveModelBehavior + Send,
    <R::Entity as EntityTrait>::Model: IntoActiveModel<<R::Entity as EntityTrait>::ActiveModel>,
{
    let saved = data
        .into_create_model()?
        .insert(db)
        .await
        .into_api_error()?;
    Ok(Some(R::from_model(saved)))
}

async fn process_update<R>(
    db: &DatabaseConnection,
    data: R,
    ctx: &ProcessContext<R, R::UriVariables>,
) -> Result<Option<R>, ApiError>
where
    R: OrmMutableResource,
    <R::Entity as EntityTrait>::ActiveModel:
        ActiveModelTrait<Entity = R::Entity> + ActiveModelBehavior + Send,
    <R::Entity as EntityTrait>::Model: IntoActiveModel<<R::Entity as EntityTrait>::ActiveModel>,
{
    let id = ctx
        .previous_data()
        .map_or_else(|| data.id().clone(), |prev| prev.id().clone());
    let updated = data
        .into_update_model(id)?
        .update(db)
        .await
        .into_api_error()?;
    Ok(Some(R::from_model(updated)))
}

async fn process_delete<R>(db: &DatabaseConnection, data: &R) -> Result<Option<R>, ApiError>
where
    R: OrmResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
{
    R::Entity::delete_by_id(data.id().clone().into())
        .exec(db)
        .await
        .into_api_error()?;
    Ok(None)
}

/// Explicit `SeaORM` single-item [`ItemProvider`] for any [`OrmResource`].
///
/// Automatically resolves `DatabaseConnection` from `App::state(db)` at startup.
pub struct OrmItemProvider<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmItemProvider<R> {
    /// Creates an [`OrmItemProvider`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> ItemProvider<R, SingleId<R::Id>> for OrmItemProvider<R>
where
    R: OrmResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn provide(&self, ctx: &ItemContext<R, SingleId<R::Id>>) -> Result<Option<R>, ApiError> {
        provide_item(&self.db, ctx).await
    }
}

/// Explicit `SeaORM` collection [`CollectionProvider`] for any [`OrmResource`].
///
/// Applies filters, ordering, and pagination automatically using [`OrmResource::base_query`],
/// [`OrmResource::column`], and [`OrmResource::from_model`].
pub struct OrmCollectionProvider<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmCollectionProvider<R> {
    /// Creates an [`OrmCollectionProvider`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> CollectionProvider<R, ()> for OrmCollectionProvider<R>
where
    R: OrmResource,
    <R::Entity as EntityTrait>::Model: Sync,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn provide(&self, ctx: &CollectionContext<R, ()>) -> Result<Page<R>, ApiError> {
        provide_collection(&self.db, ctx).await
    }
}

/// Combined `SeaORM` [`ItemProvider`] and [`CollectionProvider`] for any [`OrmResource`].
///
/// Declare `#[api(provider = OrmProvider<MyResource>)]` to serve `get`, `get_collection`, and
/// `previous_data` reads for `put`, `patch`, and `delete` with zero boilerplate.
pub struct OrmProvider<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmProvider<R> {
    /// Creates an [`OrmProvider`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> ItemProvider<R, SingleId<R::Id>> for OrmProvider<R>
where
    R: OrmResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn provide(&self, ctx: &ItemContext<R, SingleId<R::Id>>) -> Result<Option<R>, ApiError> {
        provide_item(&self.db, ctx).await
    }
}

impl<R> CollectionProvider<R, ()> for OrmProvider<R>
where
    R: OrmResource,
    <R::Entity as EntityTrait>::Model: Sync,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn provide(&self, ctx: &CollectionContext<R, ()>) -> Result<Page<R>, ApiError> {
        provide_collection(&self.db, ctx).await
    }
}

/// Explicit `SeaORM` create (`POST`) [`Processor`] for any [`OrmMutableResource`].
pub struct OrmCreateProcessor<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmCreateProcessor<R> {
    /// Creates an [`OrmCreateProcessor`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> Processor<R, R, R, R::UriVariables> for OrmCreateProcessor<R>
where
    R: OrmMutableResource,
    <R::Entity as EntityTrait>::ActiveModel:
        ActiveModelTrait<Entity = R::Entity> + ActiveModelBehavior + Send,
    <R::Entity as EntityTrait>::Model: IntoActiveModel<<R::Entity as EntityTrait>::ActiveModel>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn process(
        &self,
        data: R,
        _ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        process_create(&self.db, data).await
    }
}

/// Explicit `SeaORM` update (`PUT` / `PATCH`) [`Processor`] for any [`OrmMutableResource`].
pub struct OrmUpdateProcessor<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmUpdateProcessor<R> {
    /// Creates an [`OrmUpdateProcessor`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> Processor<R, R, R, R::UriVariables> for OrmUpdateProcessor<R>
where
    R: OrmMutableResource,
    <R::Entity as EntityTrait>::ActiveModel:
        ActiveModelTrait<Entity = R::Entity> + ActiveModelBehavior + Send,
    <R::Entity as EntityTrait>::Model: IntoActiveModel<<R::Entity as EntityTrait>::ActiveModel>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        process_update(&self.db, data, ctx).await
    }
}

/// Explicit `SeaORM` delete (`DELETE`) [`Processor`] for any [`OrmResource`].
pub struct OrmDeleteProcessor<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmDeleteProcessor<R> {
    /// Creates an [`OrmDeleteProcessor`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> Processor<R, R, R, R::UriVariables> for OrmDeleteProcessor<R>
where
    R: OrmResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn process(
        &self,
        data: R,
        _ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        process_delete(&self.db, &data).await
    }
}

/// Combined `SeaORM` [`Processor`] handling `POST`, `PUT`, `PATCH`, and `DELETE` operations for
/// any [`OrmMutableResource`].
///
/// Declare `#[api(processor = OrmProcessor<MyResource>)]` for standard CRUD writes and override
/// any individual operation with a custom processor when domain business rules apply.
pub struct OrmProcessor<R> {
    db: DatabaseConnection,
    _marker: PhantomData<fn() -> R>,
}

impl<R> OrmProcessor<R> {
    /// Creates an [`OrmProcessor`] bound to `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self {
            db,
            _marker: PhantomData,
        }
    }
}

impl<R> Processor<R, R, R, R::UriVariables> for OrmProcessor<R>
where
    R: OrmMutableResource,
    R::Id: Into<<<R::Entity as EntityTrait>::PrimaryKey as PrimaryKeyTrait>::ValueType>,
    <R::Entity as EntityTrait>::ActiveModel:
        ActiveModelTrait<Entity = R::Entity> + ActiveModelBehavior + Send,
    <R::Entity as EntityTrait>::Model: IntoActiveModel<<R::Entity as EntityTrait>::ActiveModel>,
{
    fn from_registry(registry: &StateRegistry) -> Result<Option<Self>, &'static str> {
        Ok(Some(Self::new(
            registry.resolve_state::<DatabaseConnection>()?,
        )))
    }

    async fn process(
        &self,
        data: R,
        ctx: &ProcessContext<R, R::UriVariables>,
    ) -> Result<Option<R>, ApiError> {
        match ctx.operation().kind {
            OperationKind::Post => process_create(&self.db, data).await,
            OperationKind::Put | OperationKind::Patch => process_update(&self.db, data, ctx).await,
            OperationKind::Delete => process_delete(&self.db, &data).await,
            _ => Err(ApiError::internal(
                "OrmProcessor only handles POST, PUT, PATCH, and DELETE operations.",
            )),
        }
    }
}

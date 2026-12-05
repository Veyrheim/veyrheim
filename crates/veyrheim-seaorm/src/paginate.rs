//! Numbered, partial (no-count), and cursor pagination helpers turning a SeaORM
//! [`sea_orm::Select`] into a [`veyrheim_core::Page`].

use sea_orm::sea_query::ExprTrait;
use sea_orm::{
    ConnectionTrait, EntityTrait, FromQueryResult, IntoSimpleExpr, Order, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Select, Value,
};
use veyrheim_core::{ApiError, Page, PaginationInput, ResourceId};

use crate::error::db_err_to_api_error;

/// Executes a paginated SeaORM [`Select`] query and maps each entity model into an API resource
/// via the explicit `map` closure.
///
/// - When `pagination.is_partial()` is `true`, skips the `COUNT(*)` query and fetches
///   `items_per_page + 1` rows to detect `has_next`, returning [`Page::partial`].
/// - Otherwise performs `COUNT(*)` and `LIMIT`/`OFFSET`, returning [`Page::numbered`].
///
/// # Errors
///
/// Returns an [`ApiError`] converted from [`sea_orm::DbErr`] if the database query fails.
pub async fn paginate<'db, E, C, R, F>(
    select: Select<E>,
    pagination: &PaginationInput,
    db: &'db C,
    mut map: F,
) -> Result<Page<R>, ApiError>
where
    E: EntityTrait,
    E::Model: FromQueryResult + Sized + Send + Sync + 'db,
    C: ConnectionTrait,
    F: FnMut(E::Model) -> R,
{
    if pagination.is_partial() {
        let limit = pagination.items_per_page();
        let mut models = select
            .offset(pagination.offset())
            .limit(limit.saturating_add(1))
            .all(db)
            .await
            .map_err(db_err_to_api_error)?;

        let limit_usize = usize::try_from(limit).unwrap_or(usize::MAX);
        let has_next = models.len() > limit_usize;
        models.truncate(limit_usize);

        let items = models.into_iter().map(&mut map).collect();
        return Ok(Page::partial(
            items,
            pagination.page(),
            pagination.items_per_page(),
            has_next,
        ));
    }

    let paginator = select.paginate(db, pagination.items_per_page());
    let total_items = paginator.num_items().await.map_err(db_err_to_api_error)?;
    let models = paginator
        .fetch_page(pagination.zero_based_page())
        .await
        .map_err(db_err_to_api_error)?;

    let items = models.into_iter().map(&mut map).collect();
    Ok(Page::numbered(
        items,
        pagination.page(),
        pagination.items_per_page(),
        total_items,
    ))
}

/// Executes keyset cursor pagination over a monotonically ordered column (such as a UUID v7
/// primary key), returning [`Page::cursor`] without `OFFSET` or `COUNT(*)`.
///
/// # Errors
///
/// Returns `400 Bad Request` if the incoming cursor token cannot be parsed as `K`, or an
/// [`ApiError`] converted from [`sea_orm::DbErr`] on database failure.
pub async fn paginate_cursor<'db, E, C, Col, K, R, FKey, FMap>(
    mut select: Select<E>,
    cursor_column: Col,
    pagination: &PaginationInput,
    db: &'db C,
    key_of: FKey,
    mut map: FMap,
) -> Result<Page<R>, ApiError>
where
    E: EntityTrait,
    E::Model: FromQueryResult + Sized + Send + Sync + 'db,
    C: ConnectionTrait,
    Col: IntoSimpleExpr + Copy,
    K: ResourceId + Into<Value>,
    FKey: Fn(&E::Model) -> K,
    FMap: FnMut(E::Model) -> R,
{
    let prev_cursor = if let Some(raw_cursor) = pagination.cursor() {
        let key = K::parse_id(raw_cursor)?;
        select = select.filter(cursor_column.into_simple_expr().gt(key.into()));
        Some(raw_cursor.to_owned())
    } else {
        None
    };

    let limit = pagination.items_per_page();
    let mut models = select
        .order_by(cursor_column, Order::Asc)
        .limit(limit.saturating_add(1))
        .all(db)
        .await
        .map_err(db_err_to_api_error)?;

    let limit_usize = usize::try_from(limit).unwrap_or(usize::MAX);
    let has_next = models.len() > limit_usize;
    models.truncate(limit_usize);

    let next_cursor = if has_next {
        models.last().map(|last| key_of(last).to_string())
    } else {
        None
    };

    let items = models.into_iter().map(&mut map).collect();
    Ok(Page::cursor(
        items,
        pagination.items_per_page(),
        next_cursor,
        prev_cursor,
        None,
    ))
}

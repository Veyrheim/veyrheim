//! Page-based pagination helper turning a SeaORM [`sea_orm::Select`] into a [`veyrheim_core::Page`].

use sea_orm::{ConnectionTrait, EntityTrait, FromQueryResult, PaginatorTrait, Select};
use veyrheim_core::{ApiError, Page, PaginationInput};

use crate::error::db_err_to_api_error;

/// Executes a paginated SeaORM [`Select`] query and maps each entity model into an API resource
/// via the explicit `map` closure.
///
/// Performs a `COUNT(*)` query for `hydra:totalItems` and fetches the requested page via
/// `LIMIT`/`OFFSET`, returning [`Page::numbered`].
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

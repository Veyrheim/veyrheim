//! Collection state provider for [`Author`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::{SeaOrmQueryExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page, provider};

use crate::author::mapper::{author_column, to_author};
use crate::author::{Author, entity};

/// Loads a filtered, sorted, paginated collection of [`Author`] resources.
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Author> for AuthorCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Author>) -> Result<Page<Author>, ApiError> {
        let query = entity::Entity::find()
            .apply_filters(ctx.filters(), author_column)
            .apply_order(ctx.order(), author_column);
        paginate(query, ctx.pagination(), &self.db, to_author).await
    }
}

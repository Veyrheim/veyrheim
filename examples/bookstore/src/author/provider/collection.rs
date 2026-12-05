//! Collection state provider for [`Author`].

use sea_orm::{DatabaseConnection, EntityTrait};
use veyrheim::seaorm::{SeaOrmQueryExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page};

use crate::author::mapper::{author_column, to_author};
use crate::author::{Author, entity};

/// Loads a filtered, sorted, paginated collection of [`Author`] resources.
pub struct AuthorCollectionProvider {
    db: DatabaseConnection,
}

impl AuthorCollectionProvider {
    /// Creates a new [`AuthorCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Author> for AuthorCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Author>) -> Result<Page<Author>, ApiError> {
        let query = entity::Entity::find()
            .apply_filters(ctx.filters(), author_column)
            .apply_order(ctx.order(), author_column);
        paginate(query, ctx.pagination(), &self.db, to_author).await
    }
}

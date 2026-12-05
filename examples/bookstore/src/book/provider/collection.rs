//! Collection state provider for [`Book`].

use sea_orm::{DatabaseConnection, EntityTrait, JoinType, QuerySelect, RelationTrait};
use veyrheim::orm::{OrmQueryExt, paginate, paginate_cursor};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page, provider};

use crate::book::mapper::{book_column, to_book};
use crate::book::{Book, entity};

/// Loads a filtered, sorted, paginated collection of [`Book`] resources from the database.
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        let mut query = entity::Entity::find();
        if ctx.filters().author_name.is_some() {
            query = query.join(JoinType::InnerJoin, entity::Relation::Author.def());
        }
        query = query.apply_filters(ctx.filters(), book_column);

        if ctx.pagination().cursor().is_some() {
            return paginate_cursor(
                query,
                entity::Column::Id,
                ctx.pagination(),
                &self.db,
                |m| m.id,
                to_book,
            )
            .await;
        }

        query = query.apply_order(ctx.order(), book_column);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}

//! Subresource collection provider for `/authors/{author_id}/books`.

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use veyrheim::seaorm::{SeaOrmQueryExt, paginate};
use veyrheim::{ApiError, CollectionContext, CollectionProvider, Page, provider};

use crate::book::mapper::{book_column, to_book};
use crate::book::{Book, BookAuthorBooksUriVariables, entity};

/// Loads all [`Book`] resources belonging to a specific author (`/authors/{author_id}/books`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Book, BookAuthorBooksUriVariables> for AuthorBooksCollectionProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Book, BookAuthorBooksUriVariables>,
    ) -> Result<Page<Book>, ApiError> {
        let author_id = ctx.uri_variables().author_id;
        let query = entity::Entity::find()
            .filter(entity::Column::AuthorId.eq(author_id))
            .apply_filters(ctx.filters(), book_column)
            .apply_order(ctx.order(), book_column);
        paginate(query, ctx.pagination(), &self.db, to_book).await
    }
}

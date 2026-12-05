use veyrheim::{ApiError, ApiResource, CollectionContext, CollectionProvider, Page, Uuid};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(
        subresource(
            name = "author_books",
            path = "/authors/{wrong_placeholder}/books",
            uri_variables(author_id: Uuid),
            provider = AuthorBooksProvider,
        ),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: Uuid,
}

pub struct AuthorBooksProvider;
impl CollectionProvider<Book> for AuthorBooksProvider {
    async fn provide(&self, _ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        Ok(Page::numbered(vec![], 1, 30, 0))
    }
}

fn main() {}

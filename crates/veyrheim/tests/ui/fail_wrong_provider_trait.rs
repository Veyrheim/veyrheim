use veyrheim::{ApiError, ApiResource, CollectionContext, CollectionProvider, Page};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(get(provider = BookCollectionProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
}

pub struct BookCollectionProvider;
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, _ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        Ok(Page::numbered(vec![], 1, 30, 0))
    }
}

fn main() {}

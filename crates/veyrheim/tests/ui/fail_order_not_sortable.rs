use veyrheim::{ApiError, ApiResource, CollectionContext, CollectionProvider, Page};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    order(title = "asc"),
    operations(get_collection(provider = BookCollectionProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
}

pub struct BookCollectionProvider;
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, _ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        Ok(Page::numbered(vec![], 1, 30, 0))
    }
}

fn main() {}

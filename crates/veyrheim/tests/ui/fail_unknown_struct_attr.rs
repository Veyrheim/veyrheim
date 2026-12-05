use veyrheim::{ApiError, ApiResource, ItemContext, ItemProvider};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    entity = "book",
    operations(get(provider = BookItemProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
}

pub struct BookItemProvider;
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, _ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        Ok(None)
    }
}

fn main() {}

use veyrheim::{ApiError, ApiResource, ItemContext, ItemProvider};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(patch(provider = BookItemProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
}

pub struct BookItemProvider;
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, _ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        Ok(None)
    }
}

fn main() {}

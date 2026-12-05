use veyrheim::{ApiError, ApiResource, ItemContext, ItemProvider};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/authors",
    operations(get(provider = AuthorItemProvider)),
)]
pub struct Author {
    #[api(read, identifier)]
    pub id: i32,
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(get(provider = AuthorItemProvider)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
}

pub struct AuthorItemProvider;
impl ItemProvider<Author> for AuthorItemProvider {
    async fn provide(&self, _ctx: &ItemContext<Author>) -> Result<Option<Author>, ApiError> {
        Ok(None)
    }
}

fn main() {}

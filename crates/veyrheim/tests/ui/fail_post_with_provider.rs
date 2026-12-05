use veyrheim::{ApiError, ApiResource, ItemContext, ItemProvider, ProcessContext, Processor};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(post(provider = BookItemProvider, processor = CreateBookProcessor)),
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

pub struct CreateBookProcessor;
impl Processor<Book> for CreateBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        Ok(Some(book))
    }
}

fn main() {}

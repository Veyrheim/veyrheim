use veyrheim::{ApiError, ApiResource, ProcessContext, Processor};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(delete(processor = DeleteBookProcessor)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
}

pub struct DeleteBookProcessor;
impl Processor<Book> for DeleteBookProcessor {
    async fn process(
        &self,
        _book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        Ok(None)
    }
}

fn main() {}

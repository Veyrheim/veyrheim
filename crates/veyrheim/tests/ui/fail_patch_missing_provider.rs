use veyrheim::{ApiError, ApiResource, ProcessContext, Processor};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    path = "/books",
    operations(patch(processor = UpdateBookProcessor)),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
}

pub struct UpdateBookProcessor;
impl Processor<Book> for UpdateBookProcessor {
    async fn process(
        &self,
        book: Book,
        _ctx: &ProcessContext<Book>,
    ) -> Result<Option<Book>, ApiError> {
        Ok(Some(book))
    }
}

fn main() {}

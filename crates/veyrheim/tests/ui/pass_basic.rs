use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor, StateRegistry,
};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Book",
    path = "/books",
    types = ["https://schema.org/Book"],
    pagination(items_per_page = 25, max_items_per_page = 100, client_items_per_page = true),
    operations(
        get(provider = BookItemProvider),
        get_collection(provider = BookCollectionProvider),
        post(processor = CreateBookProcessor),
        patch(provider = BookItemProvider, processor = UpdateBookProcessor),
        delete(provider = BookItemProvider, processor = DeleteBookProcessor),
    ),
)]
pub struct Book {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write, iri = "https://schema.org/name")]
    pub title: String,
    #[api(read, write)]
    pub summary: Option<String>,
}

pub struct BookItemProvider;
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, _ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        Ok(None)
    }
}

pub struct BookCollectionProvider;
impl CollectionProvider<Book> for BookCollectionProvider {
    async fn provide(&self, _ctx: &CollectionContext<Book>) -> Result<Page<Book>, ApiError> {
        Ok(Page::numbered(vec![], 1, 25, 0))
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

fn main() {
    assert_eq!(Book::METADATA.short_name, "Book");
    assert_eq!(Book::METADATA.base_path, "/books");
    assert_eq!(Book::METADATA.operations.len(), 5);
    assert_eq!(Book::iri_from_id(&42), "/books/42");

    let write_dto: BookWrite = serde_json::from_str(r#"{"title": "Dune"}"#).unwrap();
    let mut book = Book::from_write_dto(write_dto).unwrap();
    assert_eq!(book.title, "Dune");
    assert_eq!(book.summary, None);

    let patch_dto: BookPatch = serde_json::from_str(r#"{"summary": "Sci-fi"}"#).unwrap();
    book.apply_patch_dto(patch_dto).unwrap();
    assert_eq!(book.summary.as_deref(), Some("Sci-fi"));

    let mut registry = StateRegistry::new();
    registry.insert(BookItemProvider);
    registry.insert(BookCollectionProvider);
    registry.insert(CreateBookProcessor);
    registry.insert(UpdateBookProcessor);
    registry.insert(DeleteBookProcessor);

    let resolved = <Book as veyrheim::core::ResolveOperations>::resolve_operations(&registry).unwrap();
    assert_eq!(resolved.operations.len(), 5);
}

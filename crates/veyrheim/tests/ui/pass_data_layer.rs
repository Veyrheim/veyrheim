use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, Decimal, ItemContext,
    ItemProvider, Page, ProcessContext, Processor, Uuid, ValidationContext,
};

#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(context(ValidationContext))]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Article",
    path = "/articles",
    name_converter = "camel_case",
    property_filter,
    order(title = "asc"),
    related_filter(path = "author.name", kind = "search", strategy = "partial", case_insensitive),
    operations(
        get(provider = ArticleProvider),
        get_collection(provider = ArticleProvider),
        post(processor = ArticleProcessor, validation_groups = ["Default", "create"]),
        put(provider = ArticleProvider, processor = ArticleProcessor),
        patch(provider = ArticleProvider, processor = ArticleProcessor),
        delete(provider = ArticleProvider, processor = ArticleProcessor),
        subresource(
            name = "author_articles",
            path = "/authors/{author_id}/articles",
            uri_variables(author_id: Uuid),
            provider = AuthorArticlesProvider,
        ),
    ),
)]
pub struct Article {
    #[api(read, identifier)]
    pub id: Uuid,
    #[api(read, write, filter(search = "partial", case_insensitive), sortable)]
    #[garde(length(min = 1, max = 200))]
    pub title: String,
    #[api(read, write, filter(range))]
    pub word_count: i32,
    #[api(read, write, filter(range))]
    pub price: Decimal,
    #[api(read, write, filter(exists))]
    pub published_note: Option<String>,
}

pub struct ArticleProvider;
impl ItemProvider<Article> for ArticleProvider {
    async fn provide(&self, _ctx: &ItemContext<Article>) -> Result<Option<Article>, ApiError> {
        Ok(None)
    }
}
impl CollectionProvider<Article> for ArticleProvider {
    async fn provide(&self, _ctx: &CollectionContext<Article>) -> Result<Page<Article>, ApiError> {
        Ok(Page::numbered(vec![], 1, 30, 0))
    }
}

pub struct AuthorArticlesProvider;
impl CollectionProvider<Article, ArticleAuthorArticlesUriVariables> for AuthorArticlesProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Article, ArticleAuthorArticlesUriVariables>,
    ) -> Result<Page<Article>, ApiError> {
        let _author_id: Uuid = ctx.uri_variables().author_id;
        Ok(Page::numbered(vec![], 1, 30, 0))
    }
}

pub struct ArticleProcessor;
impl Processor<Article> for ArticleProcessor {
    async fn process(
        &self,
        article: Article,
        _ctx: &ProcessContext<Article>,
    ) -> Result<Option<Article>, ApiError> {
        Ok(Some(article))
    }
}

fn map_filterable(f: ArticleFilterable) -> &'static str {
    match f {
        ArticleFilterable::Title => "title",
        ArticleFilterable::WordCount => "word_count",
        ArticleFilterable::Price => "price",
        ArticleFilterable::PublishedNote => "published_note",
        ArticleFilterable::AuthorName => "author.name",
    }
}

fn main() {
    assert_eq!(map_filterable(ArticleFilterable::WordCount), "word_count");
    assert_eq!(Article::METADATA.serialized_name_for("word_count"), "wordCount");
    assert_eq!(
        Article::METADATA.serialized_name_for("published_note"),
        "publishedNote"
    );
}

//! Non-SQL in-memory providers for [`FeaturedQuote`].

use std::future::Future;

use veyrheim::{
    ApiError, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page, provider,
};

use crate::quote::FeaturedQuote;

fn sample_quotes() -> Vec<FeaturedQuote> {
    vec![
        FeaturedQuote {
            id: "fear".to_owned(),
            text: "I must not fear. Fear is the mind-killer.".to_owned(),
            attribution: "Frank Herbert, Dune".to_owned(),
            curated_by: "editor-alice".to_owned(),
        },
        FeaturedQuote {
            id: "violence".to_owned(),
            text: "Violence is the last refuge of the incompetent.".to_owned(),
            attribution: "Isaac Asimov, Foundation".to_owned(),
            curated_by: "editor-bob".to_owned(),
        },
    ]
}

/// Loads a single [`FeaturedQuote`] from the static in-memory catalog (no SQL database).
#[provider]
impl ItemProvider<FeaturedQuote> for FeaturedQuoteItemProvider {
    fn provide(
        &self,
        ctx: &ItemContext<FeaturedQuote>,
    ) -> impl Future<Output = Result<Option<FeaturedQuote>, ApiError>> + Send {
        let found = sample_quotes().into_iter().find(|q| &q.id == ctx.id());
        std::future::ready(Ok(found))
    }
}

/// Lists all [`FeaturedQuote`] entries from the static in-memory catalog (no SQL database).
#[provider]
impl CollectionProvider<FeaturedQuote> for FeaturedQuoteCollectionProvider {
    fn provide(
        &self,
        ctx: &CollectionContext<FeaturedQuote>,
    ) -> impl Future<Output = Result<Page<FeaturedQuote>, ApiError>> + Send {
        let all = sample_quotes();
        let total = all.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let items = all.into_iter().skip(offset).take(limit).collect();
        std::future::ready(Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        )))
    }
}

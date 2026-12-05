use veyrheim::{
    ApiError, ApiResource, ItemContext, ItemProvider, ProcessContext, Processor, StatusCode,
};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "LegacyItem",
    path = "/legacy-items",
    types = ["https://schema.org/Thing", "https://schema.org/CreativeWork"],
    operations(
        get(
            provider = LegacyProvider,
            deprecated = "Use /v2/items/{id}.",
            sunset = "Sat, 31 Dec 2026 23:59:59 GMT",
        ),
        post(processor = LegacyProcessor, status = 202),
        delete(provider = LegacyProvider, processor = LegacyProcessor, status = 200, deprecated),
    ),
)]
pub struct LegacyItem {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write, iri = "https://schema.org/name")]
    pub name: String,
}

pub struct LegacyProvider;
impl ItemProvider<LegacyItem> for LegacyProvider {
    async fn provide(&self, _ctx: &ItemContext<LegacyItem>) -> Result<Option<LegacyItem>, ApiError> {
        Ok(None)
    }
}

pub struct LegacyProcessor;
impl Processor<LegacyItem> for LegacyProcessor {
    async fn process(
        &self,
        item: LegacyItem,
        _ctx: &ProcessContext<LegacyItem>,
    ) -> Result<Option<LegacyItem>, ApiError> {
        Ok(Some(item))
    }
}

fn main() {
    let meta = LegacyItem::METADATA;
    assert_eq!(meta.jsonld_types.len(), 2);
    assert!(meta.operations[0].deprecated);
    assert_eq!(
        meta.operations[0].deprecation_reason,
        Some("Use /v2/items/{id}.")
    );
    assert_eq!(
        meta.operations[0].sunset,
        Some("Sat, 31 Dec 2026 23:59:59 GMT")
    );
    assert_eq!(meta.operations[1].status_code, StatusCode::from_u16(202));
    assert_eq!(meta.operations[2].status_code, StatusCode::OK);
    assert!(meta.operations[2].deprecated);
}

use veyrheim::{ApiError, ApiResource, ItemContext, ItemProvider, provider};

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "LiveNote",
    path = "/live-notes",
    mercure(private = true, include_collection = true, topics = ["/feed/notes"]),
    cache(max_age = 60, shared_max_age = 120, stale_while_revalidate = 30, public = true),
    operations(
        get(
            provider = LiveNoteProvider,
            cache(max_age = 15, public = false, vary = ["Accept", "Authorization"]),
        ),
    ),
)]
pub struct LiveNote {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub text: String,
}

#[provider]
impl ItemProvider<LiveNote> for LiveNoteProvider {
    async fn provide(&self, _ctx: &ItemContext<LiveNote>) -> Result<Option<LiveNote>, ApiError> {
        Ok(None)
    }
}

fn main() {
    let meta = LiveNote::METADATA;
    let mercure = meta.mercure.expect("mercure metadata");
    assert!(mercure.private);
    assert!(mercure.include_collection);
    assert_eq!(mercure.topics, &["/feed/notes"]);

    let res_cache = meta.cache_headers.expect("resource cache");
    assert_eq!(res_cache.max_age, Some(60));
    assert_eq!(res_cache.shared_max_age, Some(120));
    assert_eq!(res_cache.stale_while_revalidate, Some(30));
    assert_eq!(res_cache.public, Some(true));

    let op_cache = meta.operations[0].cache_headers.expect("op cache override");
    assert_eq!(op_cache.max_age, Some(15));
    assert_eq!(op_cache.public, Some(false));
}

use serde::{Deserialize, Serialize};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, EnumVariantResource, ItemContext,
    ItemProvider, Page, ProcessContext, Processor, SecurityCheckContext, StatusCode, processor,
    provider,
};

#[derive(Deserialize)]
pub struct PublishInput {
    pub publish_note: String,
}

#[derive(Serialize)]
pub struct PublishOutput {
    pub published: bool,
    pub note: String,
}

fn check_owner(ctx: &SecurityCheckContext<'_, DraftArticle>) -> bool {
    match (ctx.user, ctx.object) {
        (Some(u), Some(obj)) => u.subject() == obj.owner_id,
        _ => false,
    }
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "DraftArticle",
    path = "/draft-articles",
    provider = DraftArticleStore,
    processor = DraftArticleStore,
    security = "is_authenticated()",
    operations(
        get,
        get_collection,
        post(
            security = "is_granted('ROLE_EDITOR') or is_granted('ROLE_ADMIN')",
            messenger,
        ),
        put(
            security_post_denormalize = "is_granted('ROLE_ADMIN') or is_granted('ARTICLE_EDIT', object)",
            security_post_denormalize_fn = check_owner,
            security_message = "Only the owner or an admin can update.",
        ),
        custom(
            name = "publish",
            method = "POST",
            path = "/draft-articles/{id}/publish",
            provider = DraftArticleStore,
            processor = PublishArticleProcessor,
            input = PublishInput,
            output = PublishOutput,
            security = "is_granted('ROLE_ADMIN')",
            status = 200,
        ),
    ),
)]
pub struct DraftArticle {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
    #[api(read, write)]
    pub owner_id: String,
    #[api(read, security = "is_granted('ROLE_ADMIN')")]
    pub audit_notes: String,
}

#[derive(Default, Clone)]
pub struct DraftArticleStore;

impl ItemProvider<DraftArticle> for DraftArticleStore {
    async fn provide(
        &self,
        _ctx: &ItemContext<DraftArticle>,
    ) -> Result<Option<DraftArticle>, ApiError> {
        Ok(None)
    }
}

impl CollectionProvider<DraftArticle> for DraftArticleStore {
    async fn provide(
        &self,
        ctx: &CollectionContext<DraftArticle>,
    ) -> Result<Page<DraftArticle>, ApiError> {
        Ok(Page::numbered(
            vec![],
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            0,
        ))
    }
}

impl Processor<DraftArticle> for DraftArticleStore {
    async fn process(
        &self,
        item: DraftArticle,
        _ctx: &ProcessContext<DraftArticle>,
    ) -> Result<Option<DraftArticle>, ApiError> {
        Ok(Some(item))
    }
}

#[processor]
impl Processor<DraftArticle, PublishInput, PublishOutput> for PublishArticleProcessor {
    async fn process(
        &self,
        input: PublishInput,
        _ctx: &ProcessContext<DraftArticle>,
    ) -> Result<Option<PublishOutput>, ApiError> {
        Ok(Some(PublishOutput {
            published: true,
            note: input.publish_note,
        }))
    }
}

/// Enum API resource (read-only, zero-config providers).
#[derive(ApiResource, Clone, Copy, Debug, PartialEq, Eq)]
#[api(
    short_name = "WorkflowStage",
    path = "/workflow-stages",
    description = "Editorial workflow stages.",
)]
pub enum WorkflowStage {
    Draft,
    InReview,
    Published,
}

#[provider]
impl ItemProvider<DraftArticle> for UnusedOverrideProvider {
    async fn provide(
        &self,
        _ctx: &ItemContext<DraftArticle>,
    ) -> Result<Option<DraftArticle>, ApiError> {
        Ok(None)
    }
}

fn main() {
    let meta = DraftArticle::METADATA;
    assert!(meta.security.is_some());
    assert!(meta.properties[3].security.is_some());
    assert!(meta.operations[2].messenger);
    assert_eq!(meta.operations[2].status_code, StatusCode::from_u16(202));
    assert_eq!(meta.operations[4].name, "draftarticle_publish");
    assert_eq!(WorkflowStage::all_variants().len(), 3);
    assert_eq!(WorkflowStage::InReview.slug(), "in_review");
    assert_eq!(WorkflowStage::from_slug("published"), Some(WorkflowStage::Published));
}

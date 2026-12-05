use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor, processor, provider,
};

#[derive(Clone)]
pub struct DbPool;

#[derive(Clone)]
pub struct AuditTag(&'static str);

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    short_name = "Task",
    path = "/tasks",
    operations(
        get(provider = TaskItemProvider),
        get_collection(provider = TaskCollectionProvider),
        post(processor = CreateTaskProcessor),
    ),
)]
pub struct Task {
    #[api(read, identifier)]
    pub id: i32,
    #[api(read, write)]
    pub title: String,
}

/// Zero-dependency provider.
#[provider]
impl ItemProvider<Task> for TaskItemProvider {
    async fn provide(&self, _ctx: &ItemContext<Task>) -> Result<Option<Task>, ApiError> {
        Ok(None)
    }
}

/// Single-dependency provider.
#[provider(db: DbPool)]
impl CollectionProvider<Task> for TaskCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Task>) -> Result<Page<Task>, ApiError> {
        let _ = &self.db;
        Ok(Page::numbered(
            vec![],
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            0,
        ))
    }
}

/// Multi-dependency processor with explicit `pub(crate)` visibility.
#[processor(pub(crate), db: DbPool, tag: AuditTag)]
impl Processor<Task> for CreateTaskProcessor {
    async fn process(
        &self,
        task: Task,
        _ctx: &ProcessContext<Task>,
    ) -> Result<Option<Task>, ApiError> {
        let _ = (&self.db, self.tag.0);
        Ok(Some(task))
    }
}

fn main() {
    let _ = TaskItemProvider::new();
    let _ = TaskCollectionProvider::new(DbPool);
    let _ = CreateTaskProcessor::new(DbPool, AuditTag("audit"));
}

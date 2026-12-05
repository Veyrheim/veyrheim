//! `Author` API resource contract and SeaORM state providers/processors.

use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait};
use uuid::Uuid;
use veyrheim::seaorm::{SeaOrmQueryExt, SeaOrmResultExt, paginate};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor,
};

use crate::entity;

/// Public API contract for an author resource.
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "Author",
    path = "/authors",
    types = ["https://schema.org/Person"],
    description = "An author in the bookstore catalog.",
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(name = "asc"),
    operations(
        get(provider = AuthorItemProvider),
        get_collection(provider = AuthorCollectionProvider),
        post(processor = CreateAuthorProcessor),
        put(provider = AuthorItemProvider, processor = UpdateAuthorProcessor),
        patch(provider = AuthorItemProvider, processor = UpdateAuthorProcessor),
        delete(provider = AuthorItemProvider, processor = DeleteAuthorProcessor),
    ),
)]
pub struct Author {
    /// Canonical UUID v7 author identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Author full name.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name"
    )]
    #[garde(length(min = 1, max = 160))]
    pub name: String,

    /// Optional biography.
    #[api(read, write, filter(exists))]
    pub bio: Option<String>,
}

pub(crate) fn to_author(model: entity::author::Model) -> Author {
    Author {
        id: model.id,
        name: model.name,
        bio: model.bio,
    }
}

fn author_column(prop: AuthorFilterable) -> entity::author::Column {
    match prop {
        AuthorFilterable::Name => entity::author::Column::Name,
        AuthorFilterable::Bio => entity::author::Column::Bio,
    }
}

/// Loads a single [`Author`] by UUID v7 identifier.
pub struct AuthorItemProvider {
    db: DatabaseConnection,
}

impl AuthorItemProvider {
    /// Creates a new [`AuthorItemProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl ItemProvider<Author> for AuthorItemProvider {
    async fn provide(&self, ctx: &ItemContext<Author>) -> Result<Option<Author>, ApiError> {
        let model = entity::author::Entity::find_by_id(*ctx.id())
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(model.map(to_author))
    }
}

/// Loads a filtered, sorted, paginated collection of [`Author`] resources.
pub struct AuthorCollectionProvider {
    db: DatabaseConnection,
}

impl AuthorCollectionProvider {
    /// Creates a new [`AuthorCollectionProvider`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl CollectionProvider<Author> for AuthorCollectionProvider {
    async fn provide(&self, ctx: &CollectionContext<Author>) -> Result<Page<Author>, ApiError> {
        let query = entity::author::Entity::find()
            .apply_filters(ctx.filters(), author_column)
            .apply_order(ctx.order(), author_column);
        paginate(query, ctx.pagination(), &self.db, to_author).await
    }
}

/// Persists a newly created [`Author`] with a UUID v7 primary key.
pub struct CreateAuthorProcessor {
    db: DatabaseConnection,
}

impl CreateAuthorProcessor {
    /// Creates a new [`CreateAuthorProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Author> for CreateAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        _ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        let saved = entity::author::ActiveModel {
            id: Set(Uuid::now_v7()),
            name: Set(author.name),
            bio: Set(author.bio),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_author(saved)))
    }
}

/// Persists updates (`PUT` / `PATCH`) to an existing [`Author`].
pub struct UpdateAuthorProcessor {
    db: DatabaseConnection,
}

impl UpdateAuthorProcessor {
    /// Creates a new [`UpdateAuthorProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Author> for UpdateAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        let id = ctx.previous_data().map_or(author.id, |prev| prev.id);
        let updated = entity::author::ActiveModel {
            id: Set(id),
            name: Set(author.name),
            bio: Set(author.bio),
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_author(updated)))
    }
}

/// Deletes an existing [`Author`].
pub struct DeleteAuthorProcessor {
    db: DatabaseConnection,
}

impl DeleteAuthorProcessor {
    /// Creates a new [`DeleteAuthorProcessor`] backed by `db`.
    pub const fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl Processor<Author> for DeleteAuthorProcessor {
    async fn process(
        &self,
        author: Author,
        _ctx: &ProcessContext<Author>,
    ) -> Result<Option<Author>, ApiError> {
        entity::author::Entity::delete_by_id(author.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }
}

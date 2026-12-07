//! Batteries-included starter templates for `veyrheim new`.
//!
//! Generates self-documenting TOML configuration (`config/`), auto-discovered services
//! (`#[hook]`, `#[authenticator]`, `#[voter]`), a zero-DB enum resource (`#[api_resource]`),
//! and a starter CRUD resource slice showcasing `#[api_resource(..., orm)]`, `#[api_dto]`,
//! `#[processor]`, `garde` validation, security expressions, and HTTP caching.

use std::fmt::Write as _;
use std::path::PathBuf;

use crate::naming::{pluralize, to_kebab_case, to_snake_case};
use crate::scaffold_project::{DbKind, DocsUi};
use crate::scaffold_resource::GeneratedFile;

/// Resolved naming for the starter CRUD resource scaffolded by `veyrheim new`.
#[derive(Debug, Clone)]
pub(crate) struct StarterResource {
    pub(crate) pascal: String,
    pub(crate) snake: String,
    pub(crate) plural_snake: String,
    pub(crate) plural_kebab: String,
}

impl StarterResource {
    pub(crate) fn new(pascal: String) -> Self {
        let snake = to_snake_case(&pascal);
        let plural_snake = pluralize(&snake);
        let plural_kebab = pluralize(&to_kebab_case(&pascal));
        Self {
            pascal,
            snake,
            plural_snake,
            plural_kebab,
        }
    }

    pub(crate) fn api_path(&self) -> String {
        format!("/api/{}", self.plural_kebab)
    }
}

/// Picks the preferred documentation UI route for root redirect and terminal hints.
pub(crate) fn primary_docs_ui(docs: &[DocsUi]) -> Option<DocsUi> {
    [DocsUi::Scalar, DocsUi::Swagger, DocsUi::Redoc]
        .into_iter()
        .find(|candidate| docs.contains(candidate))
}

/// Renders `config/veyrheim.toml`, `config/openapi.toml`, and `config/api_description.md`.
pub(crate) fn generate_config_files(
    pkg_name: &str,
    port: u16,
    docs: &[DocsUi],
    starter: Option<&StarterResource>,
) -> Vec<GeneratedFile> {
    vec![
        GeneratedFile {
            relative_path: PathBuf::from("config/veyrheim.toml"),
            contents: render_veyrheim_toml(pkg_name, port, docs),
        },
        GeneratedFile {
            relative_path: PathBuf::from("config/openapi.toml"),
            contents: render_openapi_toml(pkg_name, port, starter),
        },
        GeneratedFile {
            relative_path: PathBuf::from("config/api_description.md"),
            contents: render_api_description_md(pkg_name, starter),
        },
    ]
}

fn render_veyrheim_toml(pkg_name: &str, port: u16, docs: &[DocsUi]) -> String {
    let mut s = String::from("[app]\nprefix = \"/api\"\n");
    if let Some(primary) = primary_docs_ui(docs) {
        let _ = writeln!(s, "root_redirect = \"/api{}\"", primary.route_path());
    }
    let _ = write!(
        s,
        r#"
[server]
bind = "${{BIND_ADDR:-127.0.0.1:{port}}}"

[docs]
swagger = "/docs"
"#
    );
    if docs.contains(&DocsUi::Redoc) {
        s.push_str("redoc = \"/redoc\"\n");
    }
    if docs.contains(&DocsUi::Scalar) {
        s.push_str(
            r#"scalar = "/scalar"

[docs.scalar_config]
theme = "saturn"
layout = "modern"
show_sidebar = true
default_http_client_target = "js"
default_http_client_key = "fetch"
title_suffix = " — Interactive API Reference"
"#,
        );
    }
    let _ = write!(
        s,
        r#"
[health]
path = "/health"
service = "{pkg_name}"
tag = "Operations"

[cache]
purger = "in_memory"
# [cache.default_headers]
# max_age = 30
# public = true
# etag = true
"#
    );
    s
}

fn render_openapi_toml(pkg_name: &str, port: u16, starter: Option<&StarterResource>) -> String {
    let mut s = format!(
        r#"title = "{pkg_name}"
version = "0.1.0"
description_file = "api_description.md"
entrypoint = true
entrypoint_tag = "Discovery"

[contact]
name = "{pkg_name} API Team"

[license]
name = "MIT"
url = "https://opensource.org/licenses/MIT"

[logo]
url = "https://raw.githubusercontent.com/Veyrheim/brand/main/svg/veyrheim-logo-light.svg"
alt_text = "{pkg_name}"

[[servers]]
url = "http://127.0.0.1:{port}"
description = "Local development server"
"#
    );

    if starter.is_some() {
        s.push_str(
            r#"
[[tags]]
name = "Resources"
description = "Starter CRUD resources with search, sorting, pagination, HTTP caching, and typed DTO actions."

[[tags]]
name = "Reference"
description = "Read-only JSON-LD enum lookup tables."
"#,
        );
    }

    s.push_str(
        r#"
[[tags]]
name = "Operations"
description = "Service health and readiness probes."

[[tags]]
name = "Discovery"
description = "Hydra API Entrypoint linking all top-level collections."
"#,
    );

    if starter.is_some() {
        s.push_str(
            r#"
[[tag_groups]]
name = "API"
tags = ["Resources"]

[[tag_groups]]
name = "Reference & Operations"
tags = ["Reference", "Discovery", "Operations"]

[[security_schemes]]
name = "bearerAuth"
type = "bearer_jwt"
"#,
        );
    } else {
        s.push_str(
            r#"
[[tag_groups]]
name = "Platform"
tags = ["Discovery", "Operations"]

# Uncomment to enable Bearer JWT authorization in interactive docs:
# [[security_schemes]]
# name = "bearerAuth"
# type = "bearer_jwt"
"#,
        );
    }

    s
}

fn render_api_description_md(pkg_name: &str, starter: Option<&StarterResource>) -> String {
    let quickstart = if let Some(res) = starter {
        let path = res.api_path();
        format!(
            r"## Quickstart

1. Browse `{path}` and `/api/statuses` without authentication.
2. Create a resource via `POST {path}` using `Content-Type: application/ld+json`.
3. Click **Authorize** and enter `dev-admin` to call the protected `POST {path}/{{id}}/rename` custom DTO action.
"
        )
    } else {
        String::from(
            r#"## Quickstart

1. Generate your first resource with `veyrheim make:resource Product --fields "name:String,price:Decimal"`.
2. Apply SQL migrations with `veyrheim migrations:migrate`.
3. Reload this page to explore generated endpoints, filters, and JSON-LD schemas.
"#,
        )
    };

    format!(
        r"# {pkg_name}

JSON-LD / Hydra REST API built with **Veyrheim**.

{quickstart}
## Media types & hypermedia

- Standard requests and responses use `application/ld+json` (JSON-LD 1.1 with Hydra collections, pagination views, and IRI templates).
- Partial updates (`PATCH`) use `application/merge-patch+json` (RFC 7396).
- Validation errors return `422 Unprocessable Entity` with a Hydra `ConstraintViolation` payload.
"
    )
}

/// Renders the auto-discovered starter services (`#[hook]`, `#[authenticator]`, `#[voter]`) and
/// the zero-DB enum `#[api_resource]` (`src/status.rs`).
pub(crate) fn generate_starter_services_and_enum() -> Vec<GeneratedFile> {
    vec![
        GeneratedFile {
            relative_path: PathBuf::from("src/audit_hook.rs"),
            contents: render_audit_hook(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/authenticator.rs"),
            contents: render_authenticator(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/access_voter.rs"),
            contents: render_access_voter(),
        },
        GeneratedFile {
            relative_path: PathBuf::from("src/status.rs"),
            contents: render_status_enum(),
        },
    ]
}

fn render_audit_hook() -> String {
    String::from(
        r#"//! Auto-discovered request lifecycle hook (`#[hook]`).

use std::future::Future;

use veyrheim::{ApiError, HookEvent, HookStage, LifecycleHook, Principal, hook};

/// Logs every completed API write operation via `tracing`.
#[hook]
impl LifecycleHook for AuditHook {
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send {
        if matches!(event.stage, HookStage::PostProcess) {
            tracing::info!(
                resource = event.resource.short_name,
                operation = event.operation.name,
                method = event.operation.method.as_str(),
                user = event.user.map_or("anonymous", Principal::subject),
                "operation completed"
            );
        }
        std::future::ready(Ok(()))
    }
}
"#,
    )
}

fn render_authenticator() -> String {
    String::from(
        r#"//! Auto-discovered bearer token authenticator (`#[authenticator]`).
//!
//! Replace this development authenticator with signed JWT or session verification before
//! deploying to production.

use std::future::Future;

use veyrheim::{ApiError, AuthRequest, Authenticator, Principal, authenticator};

/// Extracts a [`Principal`] from `Authorization: Bearer <token>`.
///
/// - No `Authorization` header: continues anonymously (`Ok(None)`).
/// - `Bearer dev-admin`: authenticates as an administrator (`ROLE_ADMIN`, `ROLE_USER`).
/// - Any other non-empty bearer token: authenticates as a standard user (`ROLE_USER`).
#[authenticator]
impl Authenticator for BearerAuthenticator {
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {
        let result = match request.bearer_token() {
            None => Ok(None),
            Some("dev-admin") => Ok(Some(Principal::new(
                "dev-admin",
                vec!["ROLE_ADMIN".to_owned(), "ROLE_USER".to_owned()],
            ))),
            Some(token) => Ok(Some(Principal::new(
                token.to_owned(),
                vec!["ROLE_USER".to_owned()],
            ))),
        };
        std::future::ready(result)
    }
}
"#,
    )
}

fn render_access_voter() -> String {
    String::from(
        r#"//! Auto-discovered authorization voter (`#[voter]`).

use std::any::Any;
use std::future::Future;

use veyrheim::{Principal, SecurityVoter, Vote, voter};

/// Evaluates `is_granted('RESOURCE_MANAGE')` rules across protected operations.
#[voter]
impl SecurityVoter for AccessVoter {
    fn supports(&self, attribute: &str, _resource_type: &'static str) -> bool {
        attribute == "RESOURCE_MANAGE"
    }

    fn vote(
        &self,
        _attribute: &str,
        _subject: Option<&(dyn Any + Send + Sync)>,
        _previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> impl Future<Output = Vote> + Send {
        let decision = match user {
            Some(principal) if principal.has_role("ROLE_ADMIN") => Vote::Granted,
            _ => Vote::Denied,
        };
        std::future::ready(decision)
    }
}
"#,
    )
}

fn render_status_enum() -> String {
    String::from(
        r#"//! Zero-database read-only JSON-LD enum resource (`#[api_resource]`).

use veyrheim::api_resource;

/// Canonical lifecycle states exposed at `GET /api/statuses` with HTTP `ETag` caching.
#[api_resource(
    path = "/api/statuses",
    tag = "Reference",
    cache(max_age = 3600, shared_max_age = 86400, public = true, etag = true),
)]
pub enum ItemStatus {
    /// Work in progress, not yet published.
    Draft,
    /// Publicly visible and active.
    Published,
    /// Retired from active listings.
    Archived,
}
"#,
    )
}

/// Renders the starter CRUD resource slice (`mod.rs`, `actions.rs`, `entity/mod.rs`,
/// `mapper/mod.rs`) and its SQL migration.
pub(crate) fn generate_starter_crud_slice(
    starter: &StarterResource,
    db: DbKind,
) -> Vec<GeneratedFile> {
    let pascal = &starter.pascal;
    let snake = &starter.snake;
    let plural_snake = &starter.plural_snake;
    let api_path = starter.api_path();

    vec![
        GeneratedFile {
            relative_path: PathBuf::from(format!("migrations/0001_create_{plural_snake}.sql")),
            contents: render_initial_migration(plural_snake, db),
        },
        GeneratedFile {
            relative_path: PathBuf::from(format!("src/{snake}/mod.rs")),
            contents: render_starter_resource_mod(pascal, snake, &api_path),
        },
        GeneratedFile {
            relative_path: PathBuf::from(format!("src/{snake}/actions.rs")),
            contents: render_starter_actions(pascal, snake),
        },
        GeneratedFile {
            relative_path: PathBuf::from(format!("src/{snake}/entity/mod.rs")),
            contents: render_starter_entity(plural_snake),
        },
        GeneratedFile {
            relative_path: PathBuf::from(format!("src/{snake}/mapper/mod.rs")),
            contents: render_starter_mapper(pascal, snake),
        },
    ]
}

fn render_initial_migration(table_name: &str, db: DbKind) -> String {
    let id_col = match db {
        DbKind::Sqlite => "TEXT PRIMARY KEY",
        DbKind::Postgres => "UUID PRIMARY KEY",
        DbKind::Mysql => "BINARY(16) PRIMARY KEY",
    };
    format!(
        r"-- migrate:up
CREATE TABLE IF NOT EXISTS {table_name} (
    id {id_col},
    name TEXT NOT NULL,
    description TEXT
);

-- migrate:down
DROP TABLE IF EXISTS {table_name};
"
    )
}

fn render_starter_resource_mod(pascal: &str, snake: &str, api_path: &str) -> String {
    format!(
        r#"//! `{pascal}` resource slice: pure JSON-LD contract, typed DTO action, ORM entity, and
//! mapper.

pub mod actions;
pub mod entity;
pub mod mapper;

use uuid::Uuid;
use veyrheim::api_resource;
use veyrheim::orm::OrmProvider;

use self::actions::{{Rename{pascal}Input, Rename{pascal}Output, Rename{pascal}Processor}};

/// Public API contract for `{pascal}`.
#[api_resource(
    path = "{api_path}",
    tag = "Resources",
    orm,
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(name = "asc"),
    cache(max_age = 30, public = true, etag = true),
    operations(
        get(summary = "Retrieve a {snake}"),
        get_collection(summary = "List and filter {snake}s"),
        post(summary = "Create a {snake}"),
        put(summary = "Replace a {snake}"),
        patch(summary = "Partially update a {snake}"),
        delete(summary = "Delete a {snake}"),
        custom(
            name = "rename",
            method = "POST",
            path = "{api_path}/{{id}}/rename",
            provider = OrmProvider<{pascal}>,
            processor = Rename{pascal}Processor,
            input = Rename{pascal}Input,
            output = Rename{pascal}Output,
            security = "is_granted('RESOURCE_MANAGE')",
            security_message = "Authorize with `Bearer dev-admin` to rename resources.",
            summary = "Rename a {snake} (admin)",
            status = 200,
        ),
    ),
)]
pub struct {pascal} {{
    /// Canonical UUID v7 `{snake}` identifier.
    pub id: Uuid,

    /// Display name.
    #[api(read, write, filter(search = "partial", case_insensitive), sortable, example = "Nordic Wool Coat")]
    #[garde(length(min = 1, max = 120))]
    pub name: String,

    /// Optional summary description.
    #[api(read, write, filter(exists), example = "Tailored starter item.")]
    pub description: Option<String>,
}}
"#
    )
}

fn render_starter_actions(pascal: &str, snake: &str) -> String {
    format!(
        r#"//! Custom typed DTO operation (`POST /api/.../{{id}}/rename`) for [`{pascal}`].

use sea_orm::ActiveValue::Set;
use sea_orm::{{ActiveModelTrait, DatabaseConnection}};
use uuid::Uuid;
use veyrheim::orm::OrmResultExt;
use veyrheim::{{ApiError, ProcessContext, Processor, api_dto, processor}};

use super::{{{pascal}, entity}};

/// Validated input DTO for renaming a [`{pascal}`].
#[api_dto(input)]
pub struct Rename{pascal}Input {{
    /// New display name (1 to 120 characters).
    #[api(example = "Updated {pascal}")]
    #[garde(length(min = 1, max = 120))]
    pub name: String,
}}

/// Serialized output DTO returned after renaming a [`{pascal}`].
#[api_dto(output)]
pub struct Rename{pascal}Output {{
    /// Canonical `{snake}` UUID.
    pub id: Uuid,
    /// Previous display name before the rename.
    pub previous_name: String,
    /// New persisted display name.
    pub name: String,
}}

/// Updates `{snake}.name` in place using `DatabaseConnection` injected from `App::state(...)`.
#[processor(db: DatabaseConnection)]
impl Processor<{pascal}, Rename{pascal}Input, Rename{pascal}Output> for Rename{pascal}Processor {{
    async fn process(
        &self,
        input: Rename{pascal}Input,
        ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<Rename{pascal}Output>, ApiError> {{
        let previous = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("{pascal} not found."))?;
        let previous_name = previous.name.clone();
        let saved = entity::ActiveModel {{
            id: Set(previous.id),
            name: Set(input.name),
            description: Set(previous.description.clone()),
        }}
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(Rename{pascal}Output {{
            id: saved.id,
            previous_name,
            name: saved.name,
        }}))
    }}
}}
"#
    )
}

fn render_starter_entity(table_name: &str) -> String {
    format!(
        r#"//! `SeaORM` entity model for the `{table_name}` table.

use sea_orm::entity::prelude::*;
use uuid::Uuid;

/// Database row model for `{table_name}`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "{table_name}")]
pub struct Model {{
    /// Primary key (UUID v7).
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
}}

/// `SeaORM` relations.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {{}}

impl ActiveModelBehavior for ActiveModel {{}}
"#
    )
}

fn render_starter_mapper(pascal: &str, snake: &str) -> String {
    format!(
        r"//! Explicit mapping between ORM models/columns and [`{pascal}`].

use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::ApiError;
use veyrheim::orm::{{OrmMutableResource, OrmResource}};

use super::{{{pascal}, {pascal}Filterable, entity}};

/// Maps an ORM [`entity::Model`] into a [`{pascal}`] API resource.
pub fn to_{snake}(model: entity::Model) -> {pascal} {{
    {pascal} {{
        id: model.id,
        name: model.name,
        description: model.description,
    }}
}}

/// Exhaustive compile-time mapping from [`{pascal}Filterable`] to ORM columns.
pub const fn {snake}_column(prop: {pascal}Filterable) -> entity::Column {{
    match prop {{
        {pascal}Filterable::Name => entity::Column::Name,
        {pascal}Filterable::Description => entity::Column::Description,
    }}
}}

impl OrmResource for {pascal} {{
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: {pascal}Filterable) -> entity::Column {{
        {snake}_column(prop)
    }}

    fn from_model(model: entity::Model) -> Self {{
        to_{snake}(model)
    }}
}}

impl OrmMutableResource for {pascal} {{
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {{
        Ok(entity::ActiveModel {{
            id: Set(Uuid::now_v7()),
            name: Set(self.name),
            description: Set(self.description),
        }})
    }}

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {{
        Ok(entity::ActiveModel {{
            id: Set(id),
            name: Set(self.name),
            description: Set(self.description),
        }})
    }}
}}
"
    )
}

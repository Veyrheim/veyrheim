//! Integration and snapshot tests for `veyrheim-cli` (`new`, `make:resource`, `generate:ts`).

use std::fs;
use std::path::PathBuf;

use clap::{CommandFactory, Parser};
use uuid::Uuid;
use veyrheim_cli::{
    Cli, FieldSpec, IdType, MakeResourceOptions, NewProjectOptions, OperationKind,
    TsCodegenOptions, create_project, create_resource, execute, generate_resource_files,
    generate_typescript_from_openapi,
};
use veyrheim_core::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor, SingleId,
};
use veyrheim_macros::ApiResource;
use veyrheim_openapi::{OpenApiInfo, build_openapi};

struct DummyState;

impl ItemProvider<Article, SingleId<Uuid>> for DummyState {
    fn provide(
        &self,
        _ctx: &ItemContext<Article, SingleId<Uuid>>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        std::future::ready(Ok(None))
    }
}

impl CollectionProvider<Article, ()> for DummyState {
    fn provide(
        &self,
        _ctx: &CollectionContext<Article, ()>,
    ) -> impl std::future::Future<Output = Result<Page<Article>, ApiError>> + Send {
        std::future::ready(Ok(Page::numbered(Vec::new(), 1, 30, 0)))
    }
}

impl Processor<Article, Article, Article, SingleId<Uuid>> for DummyState {
    fn process(
        &self,
        data: Article,
        _ctx: &ProcessContext<Article, SingleId<Uuid>>,
    ) -> impl std::future::Future<Output = Result<Option<Article>, ApiError>> + Send {
        std::future::ready(Ok(Some(data)))
    }
}

#[derive(ApiResource, Default, Clone, Debug)]
#[api(
    crate = ::veyrheim_core,
    short_name = "Article",
    path = "/articles",
    types = ["https://schema.org/Article"],
    description = "Published editorial article.",
    property_filter,
    provider = DummyState,
    processor = DummyState,
    operations(
        get,
        get_collection,
        post,
        put(deprecated = true),
        patch,
        delete,
    ),
)]
struct Article {
    #[api(read, identifier)]
    id: Uuid,
    #[api(read, write, filter(search = "partial"), sortable)]
    title: String,
    #[api(read, write)]
    subtitle: Option<String>,
    #[api(read, write, filter(range))]
    views: i32,
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veyrheim-cli-test-{label}-{}", Uuid::now_v7()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn make_resource_generates_clean_in_memory_slice() {
    let files = generate_resource_files(&MakeResourceOptions {
        name: "BlogPost".to_owned(),
        path: None,
        dir: PathBuf::from("src"),
        id_type: IdType::Uuid,
        operations: OperationKind::ALL.to_vec(),
        fields: FieldSpec::parse_csv("title:String,body:String,summary:Option<String>")
            .expect("parse fields"),
        orm: false,
        force: false,
    })
    .expect("generate files");

    let paths: Vec<String> = files
        .iter()
        .map(|f| f.relative_path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        paths,
        vec![
            "blog_post/mod.rs",
            "blog_post/store.rs",
            "blog_post/provider/mod.rs",
            "blog_post/provider/item.rs",
            "blog_post/provider/collection.rs",
            "blog_post/processor/mod.rs",
            "blog_post/processor/create.rs",
            "blog_post/processor/update.rs",
            "blog_post/processor/delete.rs",
        ]
    );

    let contract = &files[0].contents;
    assert!(contract.contains("short_name = \"BlogPost\""));
    assert!(contract.contains("path = \"/blog-posts\""));
    assert!(contract.contains("pub id: Uuid,"));
    assert!(
        !contract.contains("sea_orm"),
        "contract must stay persistence-free"
    );
}

#[test]
fn make_resource_generates_orm_slice_with_entity_and_mapper() {
    let tmp = unique_temp_dir("orm-res");
    let written = create_resource(&MakeResourceOptions {
        name: "Category".to_owned(),
        path: None,
        dir: tmp.clone(),
        id_type: IdType::Uuid,
        operations: OperationKind::parse_csv("get,get_collection,post,delete").expect("parse ops"),
        fields: FieldSpec::parse_csv("name:String,description:Option<String>").expect("fields"),
        orm: true,
        force: false,
    })
    .expect("create orm resource");

    assert!(tmp.join("category/mod.rs").exists());
    assert!(tmp.join("category/entity/mod.rs").exists());
    assert!(tmp.join("category/mapper/mod.rs").exists());
    assert!(tmp.join("category/provider/collection.rs").exists());
    assert!(tmp.join("category/processor/create.rs").exists());
    assert!(!tmp.join("category/processor/update.rs").exists());
    assert_eq!(written.len(), 9);

    let mapper = fs::read_to_string(tmp.join("category/mapper/mod.rs")).expect("read mapper");
    assert!(mapper.contains("CategoryFilterable::Name => entity::Column::Name"));
    assert!(mapper.contains("CategoryFilterable::Description => entity::Column::Description"));

    // Refuses overwrite without --force
    let err = create_resource(&MakeResourceOptions {
        name: "Category".to_owned(),
        path: None,
        dir: tmp.clone(),
        id_type: IdType::Uuid,
        operations: vec![OperationKind::Get],
        fields: Vec::new(),
        orm: true,
        force: false,
    })
    .unwrap_err();
    assert!(err.to_string().contains("refusing to overwrite"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn new_project_scaffolds_complete_project_tree() {
    let tmp = unique_temp_dir("new-proj");
    let project_dir = tmp.join("acme-api");

    let written = create_project(&NewProjectOptions {
        name: "AcmeApi".to_owned(),
        destination: project_dir.clone(),
        resource: "Widget".to_owned(),
        orm: true,
        port: 4000,
        force: false,
    })
    .expect("create project");

    assert!(written.len() >= 15);
    assert!(project_dir.join("Cargo.toml").exists());
    assert!(project_dir.join("src/lib.rs").exists());
    assert!(project_dir.join("src/main.rs").exists());
    assert!(project_dir.join("src/widget/mod.rs").exists());
    assert!(project_dir.join("src/widget/entity/mod.rs").exists());
    assert!(project_dir.join("tests/api_test.rs").exists());

    let cargo_toml = fs::read_to_string(project_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo_toml.contains("name = \"acme-api\""));
    assert!(cargo_toml.contains("edition = \"2024\""));
    assert!(cargo_toml.contains("\"orm\""));

    let main_rs = fs::read_to_string(project_dir.join("src/main.rs")).expect("read main.rs");
    assert!(main_rs.contains("127.0.0.1:4000"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn generate_ts_matches_snapshot_for_real_veyrheim_openapi() {
    let spec = build_openapi(
        &OpenApiInfo::new("Editorial API", "1.0.0"),
        &[Article::METADATA],
    );
    let openapi_json = serde_json::to_value(&spec).expect("serialize OpenAPI");

    let ts = generate_typescript_from_openapi(&openapi_json, &TsCodegenOptions::default())
        .expect("generate TypeScript");

    insta::assert_snapshot!("article_ts_client", ts);
}

#[tokio::test]
async fn cli_execute_generate_ts_from_file_to_file_and_types_only() {
    let tmp = unique_temp_dir("gen-ts-cli");
    let spec_path = tmp.join("openapi.json");
    let out_path = tmp.join("sdk/types.ts");

    let spec = build_openapi(
        &OpenApiInfo::new("Editorial API", "1.0.0"),
        &[Article::METADATA],
    );
    fs::write(
        &spec_path,
        serde_json::to_string_pretty(&spec).expect("json"),
    )
    .expect("write spec");

    let cli = Cli::try_parse_from([
        "veyrheim",
        "generate:ts",
        "--input",
        spec_path.to_str().unwrap(),
        "--output",
        out_path.to_str().unwrap(),
        "--types-only",
    ])
    .expect("parse cli");

    let summary = execute(cli).await.expect("execute generate:ts");
    assert!(summary.contains("Generated TypeScript"));

    let ts = fs::read_to_string(&out_path).expect("read generated ts");
    assert!(ts.contains("export interface ArticleJsonLd"));
    assert!(ts.contains("export interface HydraCollectionArticle"));
    assert!(!ts.contains("export class ApiClient"));

    let _ = fs::remove_dir_all(&tmp);
}

fn bookstore_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/bookstore")
}

async fn run_cli(args: &[&str]) -> anyhow::Result<String> {
    let mut full = Vec::with_capacity(args.len() + 2);
    full.push("veyrheim");
    full.push("--no-interaction");
    full.extend_from_slice(args);
    let cli = Cli::try_parse_from(full)?;
    execute(cli).await
}

#[test]
fn cli_command_and_execute_stay_stack_safe() {
    let handle = std::thread::Builder::new()
        .name("cli-512kb-stack".to_owned())
        .stack_size(512 * 1024)
        .spawn(|| {
            let cmd = Cli::command();
            assert!(cmd.get_subcommands().count() >= 35);
            let parsed = Cli::try_parse_from(["veyrheim", "make:resource", "Post"])
                .expect("parse make:resource on 512 KB stack");
            let command_size = std::mem::size_of::<veyrheim_cli::Command>();
            assert!(
                command_size <= 512,
                "Command enum is too large ({command_size} bytes > 512 bytes)"
            );
            let fut = execute(parsed);
            let fut_size = std::mem::size_of_val(&fut);
            assert!(
                fut_size <= 4096,
                "execute(cli) future is too large ({fut_size} bytes > 4096 bytes)"
            );
        })
        .expect("spawn 512 KB stack thread");

    handle
        .join()
        .expect("Cli::command() and Cli::try_parse_from must not overflow a 512 KB stack");
}

#[test]
fn every_listed_command_parses_in_clap() {
    let listed = veyrheim_cli::inspect_cmds::run_list();
    let cmd = Cli::command();
    let subcommand_names: std::collections::HashSet<&str> =
        cmd.get_subcommands().map(clap::Command::get_name).collect();

    let mut checked = 0usize;
    for line in listed.lines() {
        if let Some(rest) = line.strip_prefix("  ") {
            let Some(name) = rest.split_whitespace().next() else {
                continue;
            };
            if name.is_empty() || name.starts_with('-') {
                continue;
            }
            assert!(
                subcommand_names.contains(name),
                "command `{name}` listed in run_list() is not registered in Cli::command()"
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 35,
        "expected at least 35 listed commands, found {checked}"
    );
}

#[tokio::test]
async fn cli_execute_list_about_completions() {
    let list_out = run_cli(&["list"]).await.expect("list");
    assert!(list_out.contains("route:list"));
    assert!(list_out.contains("make:resource"));
    assert!(list_out.contains("migrations:migrate"));

    let bookstore = bookstore_dir();
    let bookstore_str = bookstore.to_str().unwrap();

    let about_table = run_cli(&["about", "--static-only", "--project-dir", bookstore_str])
        .await
        .expect("about table");
    assert!(about_table.contains("bookstore"));

    let about_json = run_cli(&[
        "about",
        "--format",
        "json",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("about json");
    let parsed: serde_json::Value = serde_json::from_str(&about_json).expect("valid json");
    assert!(parsed.get("veyrheim").is_some());

    let zsh = run_cli(&["completions", "zsh"]).await.expect("completions");
    assert!(zsh.contains("#compdef veyrheim"));
}

#[tokio::test]
async fn cli_execute_route_list_and_match_against_bookstore() {
    let bookstore = bookstore_dir();
    let bookstore_str = bookstore.to_str().unwrap();

    let routes = run_cli(&[
        "route:list",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("route:list");
    assert!(routes.contains("/api/books"));

    let matched = run_cli(&[
        "route:match",
        "GET",
        "/api/books/123",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("route:match");
    assert!(matched.contains("/api/books/{id}"));
    assert!(matched.contains("123"));

    let res = run_cli(&[
        "debug:resource",
        "Book",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("debug:resource");
    assert!(res.contains("Book"));

    let sec = run_cli(&[
        "debug:security",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("debug:security");
    assert!(sec.contains("Security"));

    let state = run_cli(&[
        "debug:state",
        "--static-only",
        "--project-dir",
        bookstore_str,
    ])
    .await
    .expect("debug:state");
    assert!(state.contains("Container") || state.contains("State"));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn cli_execute_all_makers_in_temp_project() {
    let tmp = unique_temp_dir("all-makers");
    let proj_dir = tmp.join("shop-api");
    let proj_str = proj_dir.to_str().unwrap();
    let src_dir = proj_dir.join("src");
    let src_str = src_dir.to_str().unwrap();
    let tests_dir = proj_dir.join("tests");
    let tests_str = tests_dir.to_str().unwrap();
    let migrations_dir = proj_dir.join("migrations");
    let migrations_str = migrations_dir.to_str().unwrap();

    let new_out = run_cli(&["new", "shop-api", "--dir", proj_str, "--db", "sqlite"])
        .await
        .expect("new project");
    assert!(new_out.contains("Created Veyrheim project"));

    run_cli(&[
        "make:resource",
        "Product",
        "--dir",
        src_str,
        "--fields",
        "title:String,price_cents:i32",
    ])
    .await
    .expect("make:resource");
    assert!(src_dir.join("product/mod.rs").exists());

    run_cli(&[
        "make:entity",
        "Order",
        "--dir",
        src_str,
        "--fields",
        "total_cents:i32",
    ])
    .await
    .expect("make:entity");
    assert!(src_dir.join("order/entity/mod.rs").exists());

    run_cli(&[
        "make:mapper",
        "Order",
        "--dir",
        src_str,
        "--fields",
        "total_cents:i32",
    ])
    .await
    .expect("make:mapper");
    assert!(src_dir.join("order/mapper/mod.rs").exists());

    run_cli(&[
        "make:provider",
        "--resource",
        "Order",
        "--kind",
        "item",
        "--dir",
        src_str,
        "--orm",
    ])
    .await
    .expect("make:provider");
    assert!(src_dir.join("order/provider/item.rs").exists());

    run_cli(&[
        "make:processor",
        "--resource",
        "Order",
        "--kind",
        "create",
        "--dir",
        src_str,
        "--orm",
    ])
    .await
    .expect("make:processor");
    assert!(src_dir.join("order/processor/create.rs").exists());

    run_cli(&[
        "make:dto",
        "Checkout",
        "--kind",
        "both",
        "--fields",
        "coupon:Option<String>",
        "--dir",
        src_str,
    ])
    .await
    .expect("make:dto");
    assert!(src_dir.join("dto/checkout.rs").exists());

    run_cli(&[
        "make:voter",
        "OrderOwnerVoter",
        "--resource",
        "Order",
        "--attribute",
        "ORDER_EDIT",
        "--dir",
        src_str,
    ])
    .await
    .expect("make:voter");
    assert!(src_dir.join("order_owner_voter.rs").exists());

    run_cli(&[
        "make:authenticator",
        "JwtAuth",
        "--kind",
        "jwt",
        "--dir",
        src_str,
    ])
    .await
    .expect("make:authenticator");
    assert!(src_dir.join("jwt_auth.rs").exists());

    run_cli(&["make:hook", "AuditHook", "--dir", src_str])
        .await
        .expect("make:hook");
    assert!(src_dir.join("audit_hook.rs").exists());

    run_cli(&[
        "make:filter",
        "InStockFilter",
        "--param",
        "in_stock",
        "--value-type",
        "bool",
        "--dir",
        src_str,
    ])
    .await
    .expect("make:filter");
    assert!(src_dir.join("filters/in_stock_filter.rs").exists());

    run_cli(&["make:test", "Product", "--dir", tests_str])
        .await
        .expect("make:test");
    assert!(tests_dir.join("product_http.rs").exists());

    run_cli(&["make:seeder", "Products", "--sql", "--dir", proj_str])
        .await
        .expect("make:seeder");
    assert!(proj_dir.join("seeds").is_dir());

    run_cli(&["make:migration", "create_orders", "--dir", migrations_str])
        .await
        .expect("make:migration");
    assert!(migrations_dir.is_dir());

    let lib_rs = fs::read_to_string(src_dir.join("lib.rs")).expect("read lib.rs");
    assert!(lib_rs.contains("pub mod product;"));
    assert!(lib_rs.contains(".resource::<Product>()"));

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn cli_execute_db_and_migrations_end_to_end() {
    let tmp = unique_temp_dir("db-e2e");
    let db_file = tmp.join("app.sqlite");
    let db_url = format!("sqlite://{}?mode=rwc", db_file.display());
    let mig_dir = tmp.join("migrations");
    let mig_str = mig_dir.to_str().unwrap();
    let seeds_dir = tmp.join("seeds");
    let seeds_str = seeds_dir.to_str().unwrap();

    run_cli(&["db:create", "--database-url", &db_url])
        .await
        .expect("db:create");
    assert!(db_file.exists());

    let gen_out = run_cli(&["migrations:generate", "create_notes", "--dir", mig_str])
        .await
        .expect("migrations:generate");
    assert!(gen_out.contains("Generated migration"));

    let mig_file = fs::read_dir(&mig_dir)
        .expect("read mig dir")
        .next()
        .expect("one migration")
        .expect("entry")
        .path();
    fs::write(
        &mig_file,
        "-- migrate:up\nCREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);\n\n-- migrate:down\nDROP TABLE notes;\n",
    )
    .expect("write migration sql");

    let status_before = run_cli(&[
        "migrations:status",
        "--dir",
        mig_str,
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:status");
    assert!(status_before.contains("pending"));

    let up_out = run_cli(&[
        "migrations:migrate",
        "--dir",
        mig_str,
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:migrate");
    assert!(up_out.contains("Applied 1 migration"));

    fs::create_dir_all(&seeds_dir).expect("create seeds dir");
    fs::write(
        seeds_dir.join("001_notes.sql"),
        "INSERT INTO notes (id, body) VALUES (1, 'hello veyrheim');\n",
    )
    .expect("write seed");

    run_cli(&["db:seed", "--dir", seeds_str, "--database-url", &db_url])
        .await
        .expect("db:seed");

    let query_out = run_cli(&[
        "db:query",
        "SELECT id, body FROM notes",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("db:query");
    assert!(query_out.contains("hello veyrheim"));

    let down_out = run_cli(&[
        "migrations:rollback",
        "--dir",
        mig_str,
        "--steps",
        "1",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:rollback");
    assert!(down_out.contains("Rolled back 1 migration"));

    let bookstore = bookstore_dir();
    let bookstore_str = bookstore.to_str().unwrap();
    let diff_out = run_cli(&[
        "migrations:diff",
        "--dry-run",
        "--project-dir",
        bookstore_str,
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:diff");
    assert!(diff_out.contains("CREATE TABLE"));

    let validate_err = run_cli(&[
        "db:schema:validate",
        "--project-dir",
        bookstore_str,
        "--database-url",
        &db_url,
    ])
    .await
    .unwrap_err();
    assert!(validate_err.to_string().contains("missing_table"));

    let fresh_out = run_cli(&[
        "migrations:fresh",
        "--dir",
        mig_str,
        "--force",
        "--seed",
        "--seeds-dir",
        seeds_str,
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:fresh");
    assert!(
        fresh_out.contains("fresh")
            || fresh_out.contains("migration")
            || fresh_out.contains("seed")
    );

    run_cli(&["db:drop", "--force", "--database-url", &db_url])
        .await
        .expect("db:drop");
    assert!(!db_file.exists());

    let _ = fs::remove_dir_all(&tmp);
}

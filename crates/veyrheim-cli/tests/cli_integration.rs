//! Integration and snapshot tests for `veyrheim-cli` (`new`, `make:resource`, `generate:ts`).

use std::fs;
use std::path::PathBuf;

use clap::{CommandFactory, Parser};
use uuid::Uuid;
use veyrheim::openapi::{OpenApiInfo, build_openapi};
use veyrheim::{
    ApiError, ApiResource, CollectionContext, CollectionProvider, ItemContext, ItemProvider, Page,
    ProcessContext, Processor, SingleId,
};
use veyrheim_cli::{
    Cli, DbKind, DocsUi, FieldSpec, MakeResourceOptions, OperationKind, ProjectScaffoldSpec,
    TsCodegenOptions, create_project_for_spec, create_resource, execute, generate_resource_files,
    generate_typescript_from_openapi,
};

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
fn make_resource_generates_clean_orm_slice() {
    let files = generate_resource_files(&MakeResourceOptions {
        name: "BlogPost".to_owned(),
        path: None,
        dir: PathBuf::from("src"),
        operations: OperationKind::ALL.to_vec(),
        fields: FieldSpec::parse_csv("title:String,body:String,summary:Option<String>")
            .expect("parse fields"),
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
            "blog_post/entity/mod.rs",
            "blog_post/mapper/mod.rs",
        ]
    );

    let contract = &files[0].contents;
    assert!(contract.contains("#[api_resource("));
    assert!(contract.contains("pub struct BlogPost"));
    assert!(contract.contains("path = \"/blog-posts\""));
    assert!(contract.contains("orm,"));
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
        operations: OperationKind::parse_csv("get,get_collection,post,delete").expect("parse ops"),
        fields: FieldSpec::parse_csv("name:String,description:Option<String>").expect("fields"),
        force: false,
    })
    .expect("create orm resource");

    assert!(tmp.join("category/mod.rs").exists());
    assert!(tmp.join("category/entity/mod.rs").exists());
    assert!(tmp.join("category/mapper/mod.rs").exists());
    assert!(!tmp.join("category/provider").exists());
    assert!(!tmp.join("category/processor").exists());
    assert_eq!(written.len(), 3);

    let mapper = fs::read_to_string(tmp.join("category/mapper/mod.rs")).expect("read mapper");
    assert!(mapper.contains("CategoryFilterable::Name => entity::Column::Name"));
    assert!(mapper.contains("CategoryFilterable::Description => entity::Column::Description"));
    assert!(mapper.contains("impl OrmResource for Category"));
    assert!(mapper.contains("impl OrmMutableResource for Category"));

    let err = create_resource(&MakeResourceOptions {
        name: "Category".to_owned(),
        path: None,
        dir: tmp.clone(),
        operations: vec![OperationKind::Get],
        fields: Vec::new(),
        force: false,
    })
    .unwrap_err();
    assert!(err.to_string().contains("refusing to overwrite"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn new_project_scaffolds_complete_project_tree() {
    let tmp = unique_temp_dir("new-proj");

    // 1. Minimal empty project (`--minimal`)
    let empty_dir = tmp.join("acme-empty");
    let empty_written = create_project_for_spec(&ProjectScaffoldSpec {
        name: "AcmeEmpty".to_owned(),
        destination: empty_dir.clone(),
        resource: None,
        minimal: true,
        db: DbKind::Sqlite,
        port: 4000,
        docs: DocsUi::DEFAULT.to_vec(),
        veyrheim_path: None,
        force: false,
    })
    .expect("create empty project");

    assert_eq!(empty_written.len(), 14);
    assert!(empty_dir.join("Cargo.toml").exists());
    assert!(empty_dir.join("build.rs").exists());
    assert!(empty_dir.join("config/veyrheim.toml").exists());
    assert!(empty_dir.join("config/openapi.toml").exists());
    assert!(empty_dir.join("config/api_description.md").exists());
    assert!(empty_dir.join(".env").exists());
    assert!(empty_dir.join(".env.example").exists());
    assert!(empty_dir.join("src/lib.rs").exists());
    assert!(empty_dir.join("src/main.rs").exists());
    assert!(empty_dir.join("tests/api_test.rs").exists());
    assert!(empty_dir.join("migrations/.gitkeep").exists());
    assert!(empty_dir.join("seeds/.gitkeep").exists());
    assert!(!empty_dir.join("src/item").exists());
    assert!(!empty_dir.join("compose.yaml").exists());

    let empty_test =
        fs::read_to_string(empty_dir.join("tests/api_test.rs")).expect("read empty api_test.rs");
    assert!(empty_test.contains("\"@type\": \"Entrypoint\""));
    assert!(empty_test.contains("\"@type\": \"hydra:ApiDocumentation\""));
    assert!(empty_test.contains("\"openapi\": \"3.1.0\""));

    // 2. Full starter project with explicit resource (`--resource Widget`)
    let project_dir = tmp.join("acme-api");
    let written = create_project_for_spec(&ProjectScaffoldSpec {
        name: "AcmeApi".to_owned(),
        destination: project_dir.clone(),
        resource: Some("Widget".to_owned()),
        minimal: false,
        db: DbKind::Sqlite,
        port: 4000,
        docs: DocsUi::DEFAULT.to_vec(),
        veyrheim_path: None,
        force: false,
    })
    .expect("create project");

    assert_eq!(written.len(), 22);
    assert!(project_dir.join("Cargo.toml").exists());
    assert!(project_dir.join(".env").exists());
    assert!(project_dir.join(".env.example").exists());
    assert!(project_dir.join("src/lib.rs").exists());
    assert!(project_dir.join("src/main.rs").exists());
    assert!(project_dir.join("src/audit_hook.rs").exists());
    assert!(project_dir.join("src/authenticator.rs").exists());
    assert!(project_dir.join("src/access_voter.rs").exists());
    assert!(project_dir.join("src/status.rs").exists());
    assert!(project_dir.join("src/widget/mod.rs").exists());
    assert!(project_dir.join("src/widget/actions.rs").exists());
    assert!(project_dir.join("src/widget/entity/mod.rs").exists());
    assert!(project_dir.join("src/widget/mapper/mod.rs").exists());
    assert!(
        project_dir
            .join("migrations/0001_create_widgets.sql")
            .exists()
    );
    assert!(project_dir.join("tests/api_test.rs").exists());
    assert!(!project_dir.join("compose.yaml").exists());

    let cargo_toml = fs::read_to_string(project_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo_toml.contains("name = \"acme-api\""));
    assert!(cargo_toml.contains("edition = \"2024\""));
    assert!(cargo_toml.contains("dotenvy = \"0.15\""));
    assert!(cargo_toml.contains("\"orm\""));

    let veyrheim_toml = fs::read_to_string(project_dir.join("config/veyrheim.toml"))
        .expect("read config/veyrheim.toml");
    assert!(veyrheim_toml.contains("127.0.0.1:4000"));

    let main_rs = fs::read_to_string(project_dir.join("src/main.rs")).expect("read main.rs");
    assert!(main_rs.contains("app.serve().await?"));
    assert!(main_rs.contains("dotenvy::dotenv()"));

    let api_test =
        fs::read_to_string(project_dir.join("tests/api_test.rs")).expect("read api_test.rs");
    assert!(!api_test.contains("sqlite::memory:"));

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

fn korsholm_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/korsholm-api")
}

async fn run_cli(args: &[&str]) -> anyhow::Result<String> {
    let has_color_flag = args
        .iter()
        .any(|arg| *arg == "--no-color" || *arg == "--color" || arg.starts_with("--color="));
    let mut full = Vec::with_capacity(args.len() + 4);
    full.push("veyrheim");
    full.push("--no-interaction");
    if !has_color_flag {
        full.push("--color");
        full.push("never");
    }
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
    let listed = veyrheim_cli::inspect_cmds::run_list_styled(veyrheim_cli::Theme::plain());
    let cmd = Cli::command();
    let subcommand_names: std::collections::HashSet<&str> =
        cmd.get_subcommands().map(clap::Command::get_name).collect();

    let mut listed_names = std::collections::HashSet::new();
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
            assert!(
                listed_names.insert(name),
                "command `{name}` listed more than once in run_list()"
            );
        }
    }

    for sub in &subcommand_names {
        assert!(
            listed_names.contains(sub),
            "subcommand `{sub}` registered in Cli::command() is missing from run_list()"
        );
    }

    assert_eq!(listed_names.len(), subcommand_names.len());
    assert_eq!(listed_names.len(), 41);
}

#[tokio::test]
async fn cli_execute_list_about_completions() {
    let list_out = run_cli(&["list"]).await.expect("list");
    assert!(list_out.contains("route:list"));
    assert!(list_out.contains("make:resource"));
    assert!(list_out.contains("migrations:migrate"));

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();

    let about_table = run_cli(&["about", "--static-only", "--project-dir", example_str])
        .await
        .expect("about table");
    assert!(about_table.contains("korsholm-api"));

    let about_json = run_cli(&[
        "about",
        "--format",
        "json",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("about json");
    let parsed: serde_json::Value = serde_json::from_str(&about_json).expect("valid json");
    assert!(parsed.get("veyrheim").is_some());

    let zsh = run_cli(&["completions", "zsh"]).await.expect("completions");
    assert!(zsh.contains("#compdef veyrheim"));
}

#[tokio::test]
async fn cli_execute_route_list_and_match_against_korsholm_api() {
    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();

    let routes = run_cli(&["route:list", "--static-only", "--project-dir", example_str])
        .await
        .expect("route:list");
    assert!(routes.contains("/api/products"));

    let matched = run_cli(&[
        "route:match",
        "GET",
        "/api/products/123",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("route:match");
    assert!(matched.contains("/api/products/{id}"));
    assert!(matched.contains("123"));

    let res = run_cli(&[
        "debug:resource",
        "Product",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("debug:resource");
    assert!(res.contains("Product"));

    let sec = run_cli(&[
        "debug:security",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("debug:security");
    assert!(sec.contains("Security"));

    let state = run_cli(&["debug:state", "--static-only", "--project-dir", example_str])
        .await
        .expect("debug:state");
    assert!(state.contains("Container") || state.contains("State"));

    let missing_res = run_cli(&[
        "debug:resource",
        "DoesNotExist",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect_err("unknown resource must error");
    assert!(missing_res.to_string().contains("DoesNotExist"));

    let unmatched = run_cli(&[
        "route:match",
        "GET",
        "/api/does-not-exist",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("route:match 404");
    assert!(unmatched.contains("404") || unmatched.contains("No route"));

    let doctor_tmp = unique_temp_dir("doctor-db");
    let doctor_db = format!(
        "sqlite://{}?mode=rwc",
        doctor_tmp.join("doctor.sqlite").display()
    );
    let doctor_json = run_cli(&[
        "doctor",
        "--format",
        "json",
        "--static-only",
        "--project-dir",
        example_str,
        "--database-url",
        &doctor_db,
    ])
    .await
    .expect("doctor json");
    let doctor_val: serde_json::Value = serde_json::from_str(&doctor_json).expect("valid json");
    assert!(doctor_val.get("checks").is_some());
    let _ = fs::remove_dir_all(&doctor_tmp);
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

    let new_out = run_cli(&[
        "new",
        "shop-api",
        "--dir",
        proj_str,
        "--db",
        "sqlite",
        "--minimal",
    ])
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
    assert!(tests_dir.join("product_http.rs").exists());
    assert!(
        fs::read_dir(&migrations_dir)
            .expect("read migrations dir")
            .filter_map(Result::ok)
            .any(|e| e
                .file_name()
                .to_string_lossy()
                .ends_with("_create_products.sql"))
    );
    assert!(
        fs::read_dir(proj_dir.join("seeds"))
            .expect("read seeds dir")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with("_product.sql"))
    );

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

    run_cli(&["make:test", "Order", "--dir", tests_str])
        .await
        .expect("make:test");
    assert!(tests_dir.join("order_http.rs").exists());

    run_cli(&["make:seeder", "Products", "--sql", "--dir", proj_str])
        .await
        .expect("make:seeder");
    assert!(proj_dir.join("seeds").is_dir());

    run_cli(&["make:migration", "create_orders", "--dir", migrations_str])
        .await
        .expect("make:migration");
    assert!(migrations_dir.is_dir());

    let lib_rs = fs::read_to_string(src_dir.join("lib.rs")).expect("read lib.rs");
    assert!(!src_dir.join("item").exists());
    assert!(lib_rs.contains("veyrheim::discover_modules!();"));
    assert!(lib_rs.contains("App::auto()"));
    assert!(!lib_rs.contains("pub mod product;"));
    assert!(!lib_rs.contains(".resource::<Product>()"));
    syn::parse_file(&lib_rs)
        .unwrap_or_else(|e| panic!("wired src/lib.rs must parse as valid Rust: {e}\n{lib_rs}"));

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

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();
    let diff_out = run_cli(&[
        "migrations:diff",
        "--dry-run",
        "--project-dir",
        example_str,
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:diff");
    assert!(diff_out.contains("CREATE TABLE"));

    let validate_err = run_cli(&[
        "db:schema:validate",
        "--project-dir",
        example_str,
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

#[tokio::test]
async fn bare_veyrheim_renders_grouped_command_list_with_and_without_no_interaction() {
    let categories = [
        "General",
        "Lifecycle",
        "Inspection & Debug",
        "Make (Code Generation)",
        "Database",
        "Migrations",
        "Codegen",
    ];

    for args in [
        &["veyrheim", "--no-interaction", "--no-color"][..],
        &["veyrheim", "--no-color"][..],
        &["veyrheim", "--color", "always"][..],
    ] {
        let cli = Cli::try_parse_from(args).expect("parse bare cli");
        assert!(cli.command.is_none());
        let out = execute(cli).await.expect("execute bare cli");
        for category in categories {
            assert!(
                out.contains(category),
                "expected category `{category}` in bare output for {args:?}"
            );
        }
        assert!(out.contains("route:list"));
        assert!(out.contains("make:resource"));
        assert!(out.contains("migrations:migrate"));
        if args.contains(&"always") {
            assert!(out.contains('\x1b'));
        } else {
            assert!(!out.contains('\x1b'));
        }
    }
}

#[test]
fn root_help_renders_all_categories_and_subcommand_help_stays_scoped() {
    let categories = [
        "General",
        "Lifecycle",
        "Inspection & Debug",
        "Make (Code Generation)",
        "Database",
        "Migrations",
        "Codegen",
    ];

    let plain_help = Cli::command_with_help(veyrheim_cli::ColorMode::Never)
        .render_help()
        .to_string();
    assert!(!plain_help.contains('\x1b'));
    for category in categories {
        assert!(
            plain_help.contains(category),
            "expected category `{category}` in plain --help"
        );
    }
    assert!(plain_help.contains("make:resource"));
    assert!(plain_help.contains("migrations:migrate"));
    assert!(plain_help.contains("Options:"));

    let colored_help = Cli::command_with_help(veyrheim_cli::ColorMode::Always)
        .render_help()
        .ansi()
        .to_string();
    assert!(colored_help.contains('\x1b'));
    for category in categories {
        assert!(
            colored_help.contains(category),
            "expected category `{category}` in colored --help"
        );
    }
    assert!(colored_help.contains("make:resource"));
    assert!(colored_help.contains("migrations:migrate"));
    assert!(colored_help.contains("Options:"));

    let sub_err = Cli::try_parse_from_styled(
        ["veyrheim", "make:resource", "--help"],
        veyrheim_cli::ColorMode::Never,
    )
    .unwrap_err();
    assert_eq!(sub_err.kind(), clap::error::ErrorKind::DisplayHelp);
    let sub_help = sub_err.to_string();
    assert!(sub_help.contains("--fields"));
    assert!(!sub_help.contains("--orm"));
    assert!(!sub_help.contains("Migrations"));
}

#[tokio::test]
async fn color_flags_control_ansi_output_and_json_stays_plain() {
    let colored_list = run_cli(&["list", "--color", "always"])
        .await
        .expect("colored list");
    assert!(
        colored_list.contains('\x1b'),
        "expected ANSI escape codes with `--color always`"
    );

    let plain_list = run_cli(&["list", "--no-color"]).await.expect("plain list");
    assert!(
        !plain_list.contains('\x1b'),
        "expected zero ANSI escapes with `--no-color`"
    );

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();
    let about_json = run_cli(&[
        "about",
        "--format",
        "json",
        "--color",
        "always",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("about json with color always");
    assert!(
        !about_json.contains('\x1b'),
        "JSON output must never contain ANSI escape sequences"
    );
    let parsed: serde_json::Value = serde_json::from_str(&about_json).expect("valid json");
    assert!(parsed.get("veyrheim").is_some());

    let colored_match = run_cli(&[
        "route:match",
        "GET",
        "/api/products/123",
        "--color",
        "always",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("colored route:match");
    assert!(colored_match.contains('\x1b'));
    assert!(strip_ansi(&colored_match).contains("/api/products/{id}"));
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[tokio::test]
async fn completions_dynamic_default_and_static_flag() {
    let dynamic_zsh = run_cli(&["completions", "zsh"])
        .await
        .expect("dynamic zsh completions");
    assert!(
        dynamic_zsh.contains("#compdef veyrheim"),
        "expected dynamic zsh completion registration to include `#compdef veyrheim`"
    );
    assert!(
        dynamic_zsh.contains("_clap_dynamic_completer_veyrheim")
            && dynamic_zsh.contains("COMPLETE=\"zsh\""),
        "expected dynamic zsh completion registration to invoke `COMPLETE=\"zsh\"`, got:\n{dynamic_zsh}"
    );

    let static_zsh = run_cli(&["completions", "zsh", "--static"])
        .await
        .expect("static zsh completions");
    assert!(
        static_zsh.contains("#compdef veyrheim"),
        "expected static zsh completion to include `#compdef veyrheim`"
    );
    assert!(
        static_zsh.contains("make:resource"),
        "expected static zsh completion to enumerate subcommands"
    );
}

#[tokio::test]
async fn make_resource_updates_existing_orm_slice_in_place() {
    let tmp = unique_temp_dir("update-resource");
    let src_dir = tmp.join("src");
    let src_str = src_dir.to_str().unwrap();
    fs::create_dir_all(&src_dir).expect("create src dir");

    run_cli(&[
        "make:resource",
        "Product",
        "--dir",
        src_str,
        "--fields",
        "title:String,price_cents:i32",
    ])
    .await
    .expect("initial make:resource");

    let update_out = run_cli(&[
        "make:resource",
        "Product",
        "--dir",
        src_str,
        "--fields",
        "sku:String,rating:Option<i32>",
    ])
    .await
    .expect("update make:resource");
    assert!(
        update_out.contains("Update resource") || update_out.contains("MODIFY"),
        "expected update summary, got:\n{update_out}"
    );

    let files = [
        src_dir.join("product/mod.rs"),
        src_dir.join("product/entity/mod.rs"),
        src_dir.join("product/mapper/mod.rs"),
    ];
    for file in &files {
        let contents = fs::read_to_string(file).expect("read updated file");
        assert!(
            contents.contains("sku"),
            "expected `sku` in `{}`:\n{contents}",
            file.display()
        );
        assert!(
            contents.contains("rating"),
            "expected `rating` in `{}`:\n{contents}",
            file.display()
        );
        syn::parse_file(&contents).unwrap_or_else(|e| {
            panic!("updated `{}` must parse as valid Rust: {e}", file.display())
        });
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn symfony_abbreviations_rewrite_and_execute_end_to_end() {
    use veyrheim_cli::prompt::NonInteractivePrompter;
    use veyrheim_cli::{Theme, rewrite_argv};

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();
    let mut non_int = NonInteractivePrompter;

    let route_argv = rewrite_argv(
        vec![
            "veyrheim".to_owned(),
            "-n".to_owned(),
            "--no-color".to_owned(),
            "r:l".to_owned(),
            "--static-only".to_owned(),
            "--project-dir".to_owned(),
            example_str.to_owned(),
        ],
        &mut non_int,
        Theme::plain(),
    )
    .expect("rewrite r:l");
    assert_eq!(route_argv[3], "route:list");
    let route_cli = Cli::try_parse_from(&route_argv).expect("parse rewritten route:list");
    let route_out = execute(route_cli).await.expect("execute route:list");
    assert!(route_out.contains("/api/products"));

    let tmp = unique_temp_dir("abbrev-make");
    let src_dir = tmp.join("src");
    let make_argv = rewrite_argv(
        vec![
            "veyrheim".to_owned(),
            "-n".to_owned(),
            "ma:r".to_owned(),
            "Gadget".to_owned(),
            "--dir".to_owned(),
            src_dir.to_str().unwrap().to_owned(),
            "--fields".to_owned(),
            "label:String".to_owned(),
        ],
        &mut non_int,
        Theme::plain(),
    )
    .expect("rewrite ma:r");
    assert_eq!(make_argv[2], "make:resource");
    let make_cli = Cli::try_parse_from(&make_argv).expect("parse rewritten make:resource");
    execute(make_cli).await.expect("execute make:resource");
    assert!(src_dir.join("gadget/mod.rs").exists());

    let sqlite_file = tmp.join("abbrev_validate.sqlite");
    let sqlite_url = format!("sqlite://{}?mode=rwc", sqlite_file.display());
    let val_argv = rewrite_argv(
        vec![
            "veyrheim".to_owned(),
            "-n".to_owned(),
            "db:s:v".to_owned(),
            "--project-dir".to_owned(),
            example_str.to_owned(),
            "--database-url".to_owned(),
            sqlite_url,
        ],
        &mut non_int,
        Theme::plain(),
    )
    .expect("rewrite db:s:v");
    assert_eq!(val_argv[2], "db:schema:validate");
    let val_cli = Cli::try_parse_from(&val_argv).expect("parse rewritten db:schema:validate");
    let val_err = execute(val_cli)
        .await
        .expect_err("empty file-backed sqlite db should report missing tables");
    assert!(val_err.to_string().contains("missing_table"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn cli_rejects_id_type_flag_on_make_resource_and_make_entity() {
    let res_err = Cli::try_parse_from(["veyrheim", "make:resource", "Book", "--id-type", "i32"])
        .expect_err("make:resource must reject --id-type");
    assert_eq!(res_err.kind(), clap::error::ErrorKind::UnknownArgument);

    let entity_err =
        Cli::try_parse_from(["veyrheim", "make:entity", "Book", "--id-type", "string"])
            .expect_err("make:entity must reject --id-type");
    assert_eq!(entity_err.kind(), clap::error::ErrorKind::UnknownArgument);
}

#[test]
fn cli_rejects_orm_flag() {
    for args in [
        &["veyrheim", "new", "demo-api", "--orm"][..],
        &["veyrheim", "make:resource", "Book", "--orm"][..],
        &["veyrheim", "make:test", "Book", "--orm"][..],
        &["veyrheim", "make:provider", "--resource", "Book", "--orm"][..],
        &["veyrheim", "make:processor", "--resource", "Book", "--orm"][..],
    ] {
        let err = Cli::try_parse_from(args)
            .expect_err(&format!("expected `--orm` to be rejected for {args:?}"));
        assert_eq!(err.kind(), clap::error::ErrorKind::UnknownArgument);
    }
}

#[tokio::test]
async fn make_resource_and_make_entity_always_emit_uuid_v7() {
    let tmp = unique_temp_dir("uuid-v7-only");
    let src_dir = tmp.join("src");
    let src_str = src_dir.to_str().expect("utf8 path");

    let orm_cli = Cli::try_parse_from([
        "veyrheim",
        "-n",
        "make:resource",
        "Invoice",
        "--dir",
        src_str,
        "--fields",
        "number:String,amount:Decimal",
        "--no-wire",
    ])
    .expect("parse make:resource");
    execute(orm_cli).await.expect("execute make:resource");

    let orm_mod = fs::read_to_string(src_dir.join("invoice/mod.rs")).expect("read invoice/mod.rs");
    let orm_entity = fs::read_to_string(src_dir.join("invoice/entity/mod.rs"))
        .expect("read invoice/entity/mod.rs");
    let orm_mapper = fs::read_to_string(src_dir.join("invoice/mapper/mod.rs"))
        .expect("read invoice/mapper/mod.rs");
    assert!(!src_dir.join("invoice/store.rs").exists());
    assert!(orm_mod.contains("pub id: Uuid,"));
    assert!(orm_entity.contains("#[sea_orm(primary_key, auto_increment = false)]"));
    assert!(orm_entity.contains("pub id: Uuid,"));
    assert!(orm_entity.contains("#[sea_orm(column_type = \"Decimal(Some((19, 4)))\")]"));
    assert!(orm_mapper.contains("id: Set(Uuid::now_v7()),"));

    let entity_cli = Cli::try_parse_from([
        "veyrheim",
        "-n",
        "make:entity",
        "AuditLog",
        "--dir",
        src_str,
        "--fields",
        "action:String",
    ])
    .expect("parse make:entity");
    execute(entity_cli).await.expect("execute make:entity");

    let standalone_entity = fs::read_to_string(src_dir.join("audit_log/entity/mod.rs"))
        .expect("read audit_log/entity/mod.rs");
    assert!(standalone_entity.contains("#[sea_orm(primary_key, auto_increment = false)]"));
    assert!(standalone_entity.contains("pub id: Uuid,"));

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn make_entity_supports_db_flag_and_belongs_to_with_related_impl() {
    let tmp = unique_temp_dir("entity-db-flag");
    let src_dir = tmp.join("src");
    let src_str = src_dir.to_str().expect("utf8 path");

    let out = run_cli(&[
        "make:entity",
        "Invoice",
        "--dir",
        src_str,
        "--db",
        "postgres",
        "--fields",
        "number:String,payload:Json",
        "--belongs-to",
        "Customer",
    ])
    .await
    .expect("make:entity with --db postgres");
    assert!(out.contains("Create entity `Invoice`"));

    let entity_src = fs::read_to_string(src_dir.join("invoice/entity/mod.rs"))
        .expect("read invoice/entity/mod.rs");
    syn::parse_file(&entity_src).expect("generated entity must parse");
    assert!(entity_src.contains("#[sea_orm(column_type = \"Json\")]"));
    assert!(entity_src.contains("pub customer_id: Uuid,"));
    assert!(entity_src.contains("belongs_to = \"crate::customer::entity::Entity\""));
    assert!(entity_src.contains("impl Related<crate::customer::entity::Entity> for Entity"));

    let bad_db_err = run_cli(&[
        "make:entity",
        "InvalidDb",
        "--dir",
        src_str,
        "--db",
        "oracle",
    ])
    .await
    .expect_err("make:entity must reject unsupported --db values");
    assert!(
        bad_db_err
            .to_string()
            .contains("expected `sqlite`, `postgres`, or `mysql`")
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn cli_new_rejects_none_db_and_scaffolds_sqlite_postgres_mysql() {
    let tmp = unique_temp_dir("new-db-modes");

    let none_dir = tmp.join("none-api");
    let none_err = run_cli(&[
        "new",
        "none-api",
        "--dir",
        none_dir.to_str().unwrap(),
        "--db",
        "none",
    ])
    .await
    .expect_err("`veyrheim new --db none` must fail");
    assert!(
        none_err
            .to_string()
            .contains("expected `sqlite`, `postgres`, or `mysql`")
    );

    let default_dir = tmp.join("default-api");
    let default_out = run_cli(&["new", "default-api", "--dir", default_dir.to_str().unwrap()])
        .await
        .expect("default new project");
    assert!(!default_out.contains("veyrheim make:resource Product"));
    assert!(default_out.contains("What's included"));
    assert!(default_out.contains("Build your API"));
    assert!(default_out.contains("veyrheim make:resource"));
    assert!(default_out.contains("veyrheim serve"));
    assert!(!default_out.contains("docker compose up -d --wait"));
    assert!(default_dir.join("src/item/mod.rs").exists());
    assert!(default_dir.join("src/status.rs").exists());
    assert!(default_dir.join("src/audit_hook.rs").exists());
    assert!(
        default_dir
            .join("migrations/0001_create_items.sql")
            .exists()
    );
    assert!(!default_dir.join("compose.yaml").exists());
    let default_cargo =
        fs::read_to_string(default_dir.join("Cargo.toml")).expect("read default Cargo.toml");
    assert!(default_cargo.contains("sqlx-sqlite"));
    assert!(default_cargo.contains("dotenvy = \"0.15\""));

    for (db_arg, driver) in [
        ("sqlite", "sqlx-sqlite"),
        ("postgres", "sqlx-postgres"),
        ("mysql", "sqlx-mysql"),
    ] {
        let proj_dir = tmp.join(format!("{db_arg}-api"));
        let out = run_cli(&[
            "new",
            &format!("{db_arg}-api"),
            "--dir",
            proj_dir.to_str().unwrap(),
            "--db",
            db_arg,
            "--minimal",
        ])
        .await
        .unwrap_or_else(|e| panic!("new --db {db_arg} failed: {e}"));

        assert!(!proj_dir.join("src/item").exists());
        assert!(proj_dir.join("migrations/.gitkeep").exists());
        assert!(!out.contains("veyrheim make:resource Product"));
        assert!(out.contains("Build your API"));
        assert!(out.contains("veyrheim make:resource"));
        assert!(out.contains("veyrheim serve"));

        let cargo = fs::read_to_string(proj_dir.join("Cargo.toml")).expect("Cargo.toml");
        assert!(cargo.contains(driver));
        assert!(cargo.contains("dotenvy = \"0.15\""));

        let env_file = fs::read_to_string(proj_dir.join(".env")).expect(".env");
        let env_example = fs::read_to_string(proj_dir.join(".env.example")).expect(".env.example");
        assert!(env_file.contains("DATABASE_URL="));
        assert_eq!(env_file, env_example);

        let main_rs = fs::read_to_string(proj_dir.join("src/main.rs")).expect("src/main.rs");
        assert!(main_rs.contains("dotenvy::from_filename(\".env.local\")"));
        assert!(main_rs.contains("dotenvy::dotenv()"));

        let api_test =
            fs::read_to_string(proj_dir.join("tests/api_test.rs")).expect("tests/api_test.rs");
        assert!(!api_test.contains("sqlite::memory:"));

        let compose_path = proj_dir.join("compose.yaml");
        match db_arg {
            "sqlite" => {
                assert!(!compose_path.exists());
                assert!(!out.contains("docker compose up -d --wait"));
            }
            "postgres" => {
                assert!(out.contains("docker compose up -d --wait"));
                let compose = fs::read_to_string(&compose_path).expect("postgres compose.yaml");
                assert!(compose.contains("image: postgres:17"));
                assert!(compose.contains("POSTGRES_USER: postgres"));
                assert!(compose.contains("POSTGRES_PASSWORD: postgres"));
                assert!(compose.contains("POSTGRES_DB: postgres_api"));
                assert!(
                    env_file.contains("postgres://postgres:postgres@127.0.0.1:5432/postgres_api")
                );
            }
            "mysql" => {
                assert!(out.contains("docker compose up -d --wait"));
                let compose = fs::read_to_string(&compose_path).expect("mysql compose.yaml");
                assert!(compose.contains("image: mysql:8.4"));
                assert!(compose.contains("MYSQL_ROOT_PASSWORD: root"));
                assert!(compose.contains("MYSQL_DATABASE: mysql_api"));
                assert!(env_file.contains("mysql://root:root@127.0.0.1:3306/mysql_api"));
            }
            _ => unreachable!(),
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn cli_db_commands_reject_in_memory_sqlite() {
    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();

    for mem_url in ["sqlite::memory:", "sqlite://:memory:"] {
        let create_err = run_cli(&["db:create", "--database-url", mem_url])
            .await
            .expect_err("db:create must reject :memory:");
        assert!(create_err.to_string().contains("in-memory SQLite"));

        let query_err = run_cli(&["db:query", "SELECT 1", "--database-url", mem_url])
            .await
            .expect_err("db:query must reject :memory:");
        assert!(query_err.to_string().contains("in-memory SQLite"));

        let validate_err = run_cli(&[
            "db:schema:validate",
            "--project-dir",
            example_str,
            "--database-url",
            mem_url,
        ])
        .await
        .expect_err("db:schema:validate must reject :memory:");
        assert!(validate_err.to_string().contains("in-memory SQLite"));
    }
}

fn replace_db_name_in_url(base_url: &str, new_db_name: &str) -> String {
    let (without_query, query) = match base_url.split_once('?') {
        Some((before, q)) => (before, Some(q)),
        None => (base_url, None),
    };
    let scheme_end = without_query
        .find("://")
        .expect("database URL must contain `://`")
        + 3;
    let scheme_and_auth = match without_query[scheme_end..].find('/') {
        Some(offset) => &without_query[..scheme_end + offset],
        None => without_query,
    };
    match query {
        Some(q) => format!("{scheme_and_auth}/{new_db_name}?{q}"),
        None => format!("{scheme_and_auth}/{new_db_name}"),
    }
}

async fn run_live_server_db_e2e(base_url: &str, backend_label: &str) {
    let hex = Uuid::now_v7().simple().to_string();
    let db_name = format!("vh_cli_{}", &hex[..16]);
    let db_url = replace_db_name_in_url(base_url, &db_name);

    let tmp = unique_temp_dir(&format!("live-{backend_label}"));
    let task_tmp = tmp.clone();
    let task_url = db_url.clone();
    let task_label = backend_label.to_owned();
    let local = tokio::task::LocalSet::new();
    let outcome = local
        .run_until(async move {
            tokio::task::spawn_local(async move {
                run_live_server_db_e2e_inner(&task_tmp, &task_url, &task_label).await
            })
            .await
        })
        .await;

    let _ = veyrheim_cli::db::drop_database(&db_url, true, true).await;
    let _ = fs::remove_dir_all(&tmp);

    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(err)) => panic!("live {backend_label} CLI E2E test failed: {err:#}"),
        Err(join_err) if join_err.is_panic() => {
            std::panic::resume_unwind(join_err.into_panic());
        }
        Err(join_err) => panic!("live {backend_label} CLI E2E task cancelled: {join_err}"),
    }
}

#[allow(clippy::too_many_lines)]
async fn run_live_server_db_e2e_inner(
    tmp: &std::path::Path,
    db_url: &str,
    backend_label: &str,
) -> anyhow::Result<()> {
    let mig_dir = tmp.join("migrations");
    let mig_str = mig_dir.to_str().unwrap();
    let seeds_dir = tmp.join("seeds");
    let seeds_str = seeds_dir.to_str().unwrap();

    let created = run_cli(&["db:create", "--database-url", db_url]).await?;
    assert!(
        created.contains("Created"),
        "expected Created message, got: {created}"
    );
    let conn = veyrheim_cli::db::test_connection(db_url).await?;
    assert!(
        conn.contains(backend_label),
        "expected `{backend_label}` in connection message, got: {conn}"
    );

    let gen_out = run_cli(&["migrations:generate", "create_notes", "--dir", mig_str]).await?;
    assert!(gen_out.contains("Generated migration"));

    let mig_file = fs::read_dir(&mig_dir)?
        .next()
        .expect("one migration file")?
        .path();
    fs::write(
        &mig_file,
        "-- migrate:up\nCREATE TABLE notes (id INT PRIMARY KEY, body TEXT NOT NULL);\n\n-- migrate:down\nDROP TABLE notes;\n",
    )?;

    let status_before = run_cli(&[
        "migrations:status",
        "--dir",
        mig_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(status_before.contains("pending"));

    let up_out = run_cli(&[
        "migrations:migrate",
        "--dir",
        mig_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(up_out.contains("Applied 1 migration"));

    fs::create_dir_all(&seeds_dir)?;
    fs::write(
        seeds_dir.join("001_notes.sql"),
        "INSERT INTO notes (id, body) VALUES (1, 'hello live db');\n",
    )?;
    let seed_out = run_cli(&["db:seed", "--dir", seeds_str, "--database-url", db_url]).await?;
    assert!(seed_out.contains("001_notes.sql"));

    let query_table = run_cli(&[
        "db:query",
        "SELECT id, body FROM notes",
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(query_table.contains("hello live db"));

    let query_json = run_cli(&[
        "db:query",
        "SELECT id, body FROM notes",
        "--format",
        "json",
        "--database-url",
        db_url,
    ])
    .await?;
    let parsed_rows: serde_json::Value = serde_json::from_str(&query_json)?;
    assert_eq!(parsed_rows[0]["body"], "hello live db");

    let down_out = run_cli(&[
        "migrations:rollback",
        "--dir",
        mig_str,
        "--steps",
        "1",
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(down_out.contains("Rolled back 1 migration"));

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();

    let validate_before = run_cli(&[
        "db:schema:validate",
        "--project-dir",
        example_str,
        "--database-url",
        db_url,
    ])
    .await
    .expect_err("empty database should fail schema validation against korsholm-api");
    assert!(validate_before.to_string().contains("missing_table"));

    let diff_dir = tmp.join("korsholm_migrations");
    let diff_dir_str = diff_dir.to_str().unwrap();
    let diff_out = run_cli(&[
        "migrations:diff",
        "init_korsholm",
        "--dir",
        diff_dir_str,
        "--project-dir",
        example_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(diff_out.contains("Generated diff migration"));

    let diff_up = run_cli(&[
        "migrations:migrate",
        "--dir",
        diff_dir_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(diff_up.contains("Applied 1 migration"));

    let validate_after = run_cli(&[
        "db:schema:validate",
        "--project-dir",
        example_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(
        validate_after.contains("Schema is valid"),
        "expected valid schema after diff migration, got: {validate_after}"
    );

    let fresh_out = run_cli(&[
        "migrations:fresh",
        "--dir",
        mig_str,
        "--force",
        "--seed",
        "--seeds-dir",
        seeds_str,
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(fresh_out.contains("Applied 1 migration"));
    assert!(fresh_out.contains("001_notes.sql"));

    let after_fresh_query = run_cli(&[
        "db:query",
        "SELECT id, body FROM notes",
        "--database-url",
        db_url,
    ])
    .await?;
    assert!(after_fresh_query.contains("hello live db"));

    let drop_out = run_cli(&["db:drop", "--force", "--database-url", db_url]).await?;
    assert!(drop_out.contains("Dropped"));

    Ok(())
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn cli_execute_inspect_json_exports_cache_purge_and_completions() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let example = korsholm_dir();
    let example_str = example.to_str().unwrap();

    let routes_json = run_cli(&[
        "route:list",
        "--method",
        "GET",
        "--resource",
        "Product",
        "--format",
        "json",
        "--static-only",
        "--project-dir",
        example_str,
    ])
    .await
    .expect("route:list json");
    let routes_val: serde_json::Value = serde_json::from_str(&routes_json).expect("valid json");
    assert!(routes_val.is_array());

    for cmd in ["debug:resource", "debug:security", "debug:state"] {
        let out = run_cli(&[
            cmd,
            "--format",
            "json",
            "--static-only",
            "--project-dir",
            example_str,
        ])
        .await
        .unwrap_or_else(|e| panic!("{cmd} json failed: {e}"));
        assert!(
            serde_json::from_str::<serde_json::Value>(&out).is_ok(),
            "{cmd} output should be valid JSON: {out}"
        );
    }

    assert!(
        run_cli(&[
            "openapi:export",
            "--static-only",
            "--project-dir",
            example_str,
        ])
        .await
        .is_err()
    );
    assert!(
        run_cli(&[
            "hydra:export",
            "--static-only",
            "--project-dir",
            example_str,
        ])
        .await
        .is_err()
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let openapi_body = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "CLI Mock", "version": "1.0.0" },
        "paths": {}
    })
    .to_string();
    let hydra_body = serde_json::json!({
        "@context": "https://www.w3.org/ns/hydra/core",
        "@type": "ApiDocumentation",
        "title": "CLI Mock"
    })
    .to_string();

    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let Ok(n) = socket.read(&mut buf).await else {
                continue;
            };
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, content_type, body) = if req.starts_with("GET /docs.json ") {
                ("200 OK", "application/json", openapi_body.as_str())
            } else if req.starts_with("GET /docs.jsonld ") {
                ("200 OK", "application/ld+json", hydra_body.as_str())
            } else if req.starts_with("BAN ") {
                ("200 OK", "text/plain", "purged")
            } else {
                ("404 Not Found", "text/plain", "not found")
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });

    let openapi_out = run_cli(&[
        "openapi:export",
        "--url",
        &base_url,
        "--project-dir",
        example_str,
    ])
    .await
    .expect("openapi:export live");
    assert!(openapi_out.contains("CLI Mock"));

    let hydra_out = run_cli(&[
        "hydra:export",
        "--url",
        &base_url,
        "--project-dir",
        example_str,
    ])
    .await
    .expect("hydra:export live");
    assert!(hydra_out.contains("ApiDocumentation"));

    let purge_out = run_cli(&["cache:purge", "/api/books/1", "--url", &base_url])
        .await
        .expect("cache:purge");
    assert!(purge_out.contains("200") || purge_out.contains("Purged"));

    server.abort();

    for shell in ["bash", "fish", "powershell"] {
        let comp = run_cli(&["completions", shell])
            .await
            .unwrap_or_else(|e| panic!("completions {shell} failed: {e}"));
        assert_ne!(comp.trim(), "");
    }
}

#[tokio::test]
async fn cli_execute_db_flags_and_json_outputs() {
    let tmp = unique_temp_dir("cli-db-flags");
    let mig_dir = tmp.join("migrations");
    fs::create_dir_all(&mig_dir).unwrap();
    let db_path = tmp.join("flags.sqlite");
    let db_url = format!("sqlite://{}?mode=rwc", db_path.display());

    run_cli(&["db:create", "--if-not-exists", "--database-url", &db_url])
        .await
        .expect("first db:create --if-not-exists");
    run_cli(&["db:create", "--if-not-exists", "--database-url", &db_url])
        .await
        .expect("second db:create --if-not-exists");

    let status_json = run_cli(&[
        "migrations:status",
        "--dir",
        mig_dir.to_str().unwrap(),
        "--format",
        "json",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("migrations:status json");
    assert!(serde_json::from_str::<serde_json::Value>(&status_json).is_ok());

    let query_json = run_cli(&[
        "db:query",
        "SELECT 1 AS ok",
        "--format",
        "json",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("db:query json");
    assert!(query_json.contains("\"ok\": 1"));

    run_cli(&[
        "db:drop",
        "--if-exists",
        "--force",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("first db:drop --if-exists --force");
    run_cli(&[
        "db:drop",
        "--if-exists",
        "--force",
        "--database-url",
        &db_url,
    ])
    .await
    .expect("second db:drop --if-exists --force");

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn cli_new_docs_ui_selection_and_next_steps() {
    let tmp = unique_temp_dir("new-docs-ui");

    let default_dir = tmp.join("default-docs");
    let default_out = run_cli(&[
        "new",
        "default-docs",
        "--dir",
        default_dir.to_str().unwrap(),
    ])
    .await
    .expect("default new");
    assert!(!default_out.contains("veyrheim make:resource Product"));
    assert!(default_out.contains("Build your API"));
    assert!(default_out.contains("veyrheim make:authenticator"));
    assert!(default_out.contains("veyrheim make:voter"));
    assert!(default_out.contains("veyrheim make:hook"));
    assert!(default_out.contains("veyrheim list"));

    let default_cargo = fs::read_to_string(default_dir.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        default_cargo.contains(r#"features = ["openapi", "swagger-ui", "scalar", "orm", "cache"]"#)
    );
    let default_cfg =
        fs::read_to_string(default_dir.join("config/veyrheim.toml")).expect("config/veyrheim.toml");
    assert!(default_cfg.contains(r#"prefix = "/api""#));
    assert!(default_cfg.contains(r#"root_redirect = "/api/scalar""#));
    assert!(default_cfg.contains(r#"swagger = "/docs""#));
    assert!(default_cfg.contains(r#"scalar = "/scalar""#));
    assert!(!default_cfg.contains(r#"redoc = "/redoc""#));
    assert!(default_dir.join("src/item/mod.rs").exists());
    assert!(default_dir.join("src/item/actions.rs").exists());
    assert!(default_dir.join("src/status.rs").exists());
    assert!(default_dir.join("src/audit_hook.rs").exists());
    assert!(default_dir.join("src/authenticator.rs").exists());
    assert!(default_dir.join("src/access_voter.rs").exists());
    let default_lib = fs::read_to_string(default_dir.join("src/lib.rs")).expect("src/lib.rs");
    assert!(default_lib.contains("veyrheim::discover_modules!();"));
    assert!(default_lib.contains("App::auto()"));
    let default_main = fs::read_to_string(default_dir.join("src/main.rs")).expect("src/main.rs");
    assert!(default_main.contains("(docs: http://{addr}/api/scalar)"));
    let default_readme = fs::read_to_string(default_dir.join("README.md")).expect("README.md");
    assert!(default_readme.contains("Swagger UI"));
    assert!(default_readme.contains("Scalar"));
    assert!(!default_readme.contains("ReDoc"));
    assert!(default_readme.contains("## Starter Features"));
    assert!(default_readme.contains("## Build Your API"));
    assert!(!default_readme.contains("veyrheim make:resource Product"));

    let custom_dir = tmp.join("custom-docs");
    run_cli(&[
        "new",
        "custom-docs",
        "--dir",
        custom_dir.to_str().unwrap(),
        "--docs",
        "scalar,redoc",
    ])
    .await
    .expect("custom docs new");
    let custom_cargo = fs::read_to_string(custom_dir.join("Cargo.toml")).expect("Cargo.toml");
    assert!(custom_cargo.contains(r#"features = ["openapi", "scalar", "redoc", "orm", "cache"]"#));
    assert!(!custom_cargo.contains("swagger-ui"));
    let custom_cfg =
        fs::read_to_string(custom_dir.join("config/veyrheim.toml")).expect("config/veyrheim.toml");
    assert!(custom_cfg.contains(r#"swagger = "/docs""#));
    assert!(custom_cfg.contains(r#"scalar = "/scalar""#));
    assert!(custom_cfg.contains(r#"redoc = "/redoc""#));
    let custom_main = fs::read_to_string(custom_dir.join("src/main.rs")).expect("src/main.rs");
    assert!(custom_main.contains("(docs: http://{addr}/api/scalar)"));
    let custom_readme = fs::read_to_string(custom_dir.join("README.md")).expect("README.md");
    assert!(!custom_readme.contains("Swagger UI"));
    assert!(custom_readme.contains("Scalar"));
    assert!(custom_readme.contains("ReDoc"));

    let none_dir = tmp.join("none-docs");
    run_cli(&[
        "new",
        "none-docs",
        "--dir",
        none_dir.to_str().unwrap(),
        "--docs",
        "none",
    ])
    .await
    .expect("none docs new");
    let none_cargo = fs::read_to_string(none_dir.join("Cargo.toml")).expect("Cargo.toml");
    assert!(none_cargo.contains(r#"features = ["openapi", "orm", "cache"]"#));
    let none_cfg =
        fs::read_to_string(none_dir.join("config/veyrheim.toml")).expect("config/veyrheim.toml");
    assert!(none_cfg.contains(r#"swagger = "/docs""#));
    assert!(!none_cfg.contains("root_redirect"));
    assert!(!none_cfg.contains(r#"scalar = "/scalar""#));
    assert!(!none_cfg.contains(r#"redoc = "/redoc""#));
    let none_main = fs::read_to_string(none_dir.join("src/main.rs")).expect("src/main.rs");
    assert!(none_main.contains("(openapi: http://{addr}/api/docs.json)"));
    let none_readme = fs::read_to_string(none_dir.join("README.md")).expect("README.md");
    assert!(none_readme.contains("OpenAPI 3.1 JSON"));
    assert!(!none_readme.contains("Swagger UI"));
    assert!(!none_readme.contains("Scalar"));
    assert!(!none_readme.contains("ReDoc"));

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn make_resource_auto_creates_companions_and_respects_opt_out_flags() {
    let tmp = unique_temp_dir("resource-companions");
    let proj_dir = tmp.join("store-api");
    let proj_str = proj_dir.to_str().unwrap();
    let src_dir = proj_dir.join("src");
    let src_str = src_dir.to_str().unwrap();

    run_cli(&["new", "store-api", "--dir", proj_str, "--db", "sqlite"])
        .await
        .expect("new project");

    run_cli(&[
        "make:resource",
        "Product",
        "--dir",
        src_str,
        "--fields",
        "title:String,price:Decimal,in_stock:bool",
    ])
    .await
    .expect("make:resource Product");

    let mig_entry = fs::read_dir(proj_dir.join("migrations"))
        .expect("read migrations")
        .filter_map(Result::ok)
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with("_create_products.sql")
        })
        .expect("expected generated migration for products");
    let mig_sql = fs::read_to_string(mig_entry.path()).expect("read migration");
    assert!(mig_sql.contains("CREATE TABLE \"products\""));
    assert!(mig_sql.contains("\"title\" TEXT NOT NULL"));
    assert!(mig_sql.contains("\"price\" REAL NOT NULL"));
    assert!(mig_sql.contains("\"in_stock\" INTEGER NOT NULL"));

    let seed_entry = fs::read_dir(proj_dir.join("seeds"))
        .expect("read seeds")
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().ends_with("_product.sql"))
        .expect("expected generated seeder for product");
    let seed_sql = fs::read_to_string(seed_entry.path()).expect("read seeder");
    assert!(seed_sql.contains("INSERT INTO products (id, title, price, in_stock)"));
    assert!(seed_sql.contains("'Sample title', 10.00, 1"));

    let test_rs =
        fs::read_to_string(proj_dir.join("tests/product_http.rs")).expect("read product_http.rs");
    syn::parse_file(&test_rs).expect("product_http.rs must parse");
    assert!(test_rs.contains("create_table_from_entity(store_api::product::entity::Entity)"));
    assert!(test_rs.contains("\"title\": \"Sample title\""));
    assert!(test_rs.contains("\"price\": \"10.00\""));
    assert!(test_rs.contains("\"in_stock\": true"));

    run_cli(&[
        "make:resource",
        "Tag",
        "--dir",
        src_str,
        "--fields",
        "label:String",
        "--no-migration",
        "--no-seeder",
        "--no-test",
    ])
    .await
    .expect("make:resource Tag with opt-out flags");

    assert!(src_dir.join("tag/mod.rs").exists());
    assert!(!proj_dir.join("tests/tag_http.rs").exists());
    assert!(
        !fs::read_dir(proj_dir.join("migrations"))
            .expect("read migrations")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains("create_tags"))
    );
    assert!(
        !fs::read_dir(proj_dir.join("seeds"))
            .expect("read seeds")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with("_tag.sql"))
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
#[ignore = "requires TEST_POSTGRES_URL"]
async fn cli_execute_db_and_migrations_live_postgres() {
    let base_url = std::env::var("TEST_POSTGRES_URL")
        .expect("TEST_POSTGRES_URL must be set to run live PostgreSQL CLI tests");
    run_live_server_db_e2e(&base_url, "postgres").await;
}

#[tokio::test]
#[ignore = "requires TEST_MYSQL_URL"]
async fn cli_execute_db_and_migrations_live_mysql() {
    let base_url = std::env::var("TEST_MYSQL_URL")
        .expect("TEST_MYSQL_URL must be set to run live MySQL CLI tests");
    run_live_server_db_e2e(&base_url, "mysql").await;
}

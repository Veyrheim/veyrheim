//! Integration and snapshot tests for `veyrheim-cli` (`new`, `make:resource`, `generate:ts`).

use std::fs;
use std::path::PathBuf;

use clap::Parser;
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
        seaorm: false,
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
fn make_resource_generates_seaorm_slice_with_entity_and_mapper() {
    let tmp = unique_temp_dir("seaorm-res");
    let written = create_resource(&MakeResourceOptions {
        name: "Category".to_owned(),
        path: None,
        dir: tmp.clone(),
        id_type: IdType::Uuid,
        operations: OperationKind::parse_csv("get,get_collection,post,delete").expect("parse ops"),
        fields: FieldSpec::parse_csv("name:String,description:Option<String>").expect("fields"),
        seaorm: true,
        force: false,
    })
    .expect("create seaorm resource");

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
        seaorm: true,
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
        seaorm: true,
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
    assert!(cargo_toml.contains("sea-orm"));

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

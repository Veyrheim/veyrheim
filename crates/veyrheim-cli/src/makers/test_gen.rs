//! Generator for `veyrheim make:test`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile, OperationKind};

/// Options for `veyrheim make:test`.
#[derive(Debug, Clone)]
pub struct MakeTestOptions {
    /// Resource name in `PascalCase` (e.g. `Article`).
    pub resource: String,
    /// Crate identifier to import from (e.g. `my_api`).
    pub crate_name: String,
    /// Optional explicit base route path (defaults to `/<plural-kebab>`).
    pub path: Option<String>,
    /// Output directory for integration tests (defaults to `tests`).
    pub dir: PathBuf,
    /// Non-identifier fields on the target resource (used to construct valid POST payloads).
    pub fields: Vec<FieldSpec>,
    /// Operations enabled on the target resource (empty defaults to standard CRUD).
    pub operations: Vec<OperationKind>,
    /// Optional resource-level security expression (e.g. `is_granted('ROLE_USER')`).
    pub security: Option<String>,
    /// Whether the resource has a `SeaORM` entity whose table should be created in tests.
    pub has_orm_entity: bool,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeTestOptions`] interactively with resource autocomplete and automatic
/// `base_path` inference from `index`.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_test_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    resource: Option<String>,
    crate_name: Option<String>,
    path: Option<String>,
    dir: PathBuf,
    force: bool,
) -> Result<MakeTestOptions> {
    let suggestions = index.resource_names();
    let resolved_resource = if let Some(r) = resource {
        r
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid resource identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Target resource for integration test (PascalCase, e.g. Book)")
                .placeholder("Book")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let indexed_resource = index.find_resource(&resolved_resource);
    let resolved_path = path.or_else(|| indexed_resource.map(|r| r.base_path.clone()));
    let resolved_crate_name = crate_name
        .or_else(|| index.package_name.clone())
        .unwrap_or_else(|| "my_api".to_owned());
    let has_orm_entity = indexed_resource.is_some_and(|r| r.has_entity);
    let fields = indexed_resource
        .map(|r| {
            r.fields
                .iter()
                .filter(|f| !f.is_identifier)
                .map(|f| FieldSpec {
                    name: f.name.clone(),
                    rust_type: f.rust_type.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let operations = indexed_resource
        .map(|r| {
            r.operations
                .iter()
                .filter_map(|op| OperationKind::parse_csv(op).ok())
                .flatten()
                .collect()
        })
        .unwrap_or_default();

    Ok(MakeTestOptions {
        resource: resolved_resource,
        crate_name: resolved_crate_name,
        path: resolved_path,
        dir,
        fields,
        operations,
        security: None,
        has_orm_entity,
        force,
    })
}

fn sample_json_value(field: &FieldSpec) -> String {
    if let Some(target) = field.iri_target() {
        let target_plural = pluralize(&to_kebab_case(target));
        return format!("\"/{target_plural}/01950000-0000-7000-8000-000000000001\"");
    }
    if field.is_embedded() || field.is_json_value() {
        return "{}".to_owned();
    }
    if field.is_decimal() {
        return "\"10.00\"".to_owned();
    }
    if field.is_bool() {
        return "true".to_owned();
    }
    match field.rust_type.as_str() {
        "i16" | "i32" | "i64" | "u16" | "u32" | "u64" => "1".to_owned(),
        "f32" | "f64" => "1.0".to_owned(),
        "Uuid" | "uuid::Uuid" => "\"01950000-0000-7000-8000-000000000001\"".to_owned(),
        "Vec<String>" => r#"["sample"]"#.to_owned(),
        _ => format!("\"Sample {}\"", field.name),
    }
}

fn render_post_payload(pascal: &str, fields: &[FieldSpec]) -> String {
    if fields.is_empty() {
        return format!("json!({{ \"name\": \"Sample {pascal}\" }})");
    }
    let entries: Vec<String> = fields
        .iter()
        .filter(|f| !f.is_option() && !f.is_datetime() && !f.is_naive_date())
        .map(|f| format!("\"{}\": {}", f.name, sample_json_value(f)))
        .collect();
    if entries.is_empty() {
        "json!({})".to_owned()
    } else {
        format!("json!({{ {} }})", entries.join(", "))
    }
}

struct RenderedTestBody {
    body: String,
    needs_json: bool,
    needs_resource_import: bool,
}

fn render_test_body(
    pascal: &str,
    base_path: &str,
    fields: &[FieldSpec],
    operations: &[OperationKind],
    is_secured: bool,
) -> RenderedTestBody {
    let has_get = operations.contains(&OperationKind::Get);
    let has_get_collection = operations.contains(&OperationKind::GetCollection);
    let has_post = operations.contains(&OperationKind::Post);
    let has_delete = operations.contains(&OperationKind::Delete);

    let mut needs_json = false;
    let mut needs_resource_import = false;
    let mut body = String::new();

    if is_secured {
        if has_get_collection {
            let _ = write!(
                body,
                "    // Attach your authentication headers to test authorized CRUD flows.\n\
                 \x20   let resp = client.get(\"{base_path}\").await;\n\
                 \x20   assert!(matches!(resp.status().as_u16(), 401 | 403));\n"
            );
        } else if has_post {
            needs_json = true;
            let payload = render_post_payload(pascal, fields);
            let _ = write!(
                body,
                "    // Attach your authentication headers to test authorized CRUD flows.\n\
                 \x20   let resp = client.post(\"{base_path}\", &{payload}).await;\n\
                 \x20   assert!(matches!(resp.status().as_u16(), 401 | 403));\n"
            );
        } else {
            let _ = write!(
                body,
                "    // Attach your authentication headers to test authorized CRUD flows.\n\
                 \x20   let resp = client\n\
                 \x20       .get(\"{base_path}/01950000-0000-7000-8000-000000000001\")\n\
                 \x20       .await;\n\
                 \x20   assert!(matches!(resp.status().as_u16(), 401 | 403));\n"
            );
        }
    } else if has_post {
        needs_json = true;
        needs_resource_import = true;
        let payload = render_post_payload(pascal, fields);
        let _ = write!(
            body,
            "    let created = client\n\
             \x20       .post(\"{base_path}\", &{payload})\n\
             \x20       .await;\n\
             \x20   created\n\
             \x20       .assert_created()\n\
             \x20       .assert_jsonld_content_type()\n\
             \x20       .assert_matches_resource_schema::<{pascal}>();\n"
        );
        if has_get || has_delete {
            body.push_str(
                "\n    let iri = created.json()[\"@id\"]\n\
                 \x20       .as_str()\n\
                 \x20       .expect(\"created resource @id\")\n\
                 \x20       .to_owned();\n",
            );
        }
        if has_get_collection {
            let _ = write!(
                body,
                "\n    client\n\
                 \x20       .get(\"{base_path}\")\n\
                 \x20       .await\n\
                 \x20       .assert_ok()\n\
                 \x20       .assert_matches_collection_schema::<{pascal}>();\n"
            );
        }
        if has_get {
            let _ = write!(
                body,
                "\n    client\n\
                 \x20       .get(&iri)\n\
                 \x20       .await\n\
                 \x20       .assert_ok()\n\
                 \x20       .assert_matches_resource_schema::<{pascal}>();\n"
            );
        }
        if has_delete {
            body.push_str("\n    client.delete(&iri).await.assert_no_content();\n");
            if has_get {
                body.push_str("    client.get(&iri).await.assert_hydra_error(404);\n");
            }
        }
    } else if has_get_collection {
        needs_resource_import = true;
        let _ = write!(
            body,
            "    client\n\
             \x20       .get(\"{base_path}\")\n\
             \x20       .await\n\
             \x20       .assert_ok()\n\
             \x20       .assert_matches_collection_schema::<{pascal}>();\n"
        );
    } else {
        body.push_str("    client.get(\"/\").await.assert_ok();\n");
    }

    RenderedTestBody {
        body,
        needs_json,
        needs_resource_import,
    }
}

/// Renders an end-to-end `veyrheim::test::TestClient` integration test without touching disk.
///
/// # Errors
///
/// Returns an error if the resource or crate name is invalid.
pub fn generate_test_files(opts: &MakeTestOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.resource);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid resource name `{}`", opts.resource);
    }
    let crate_ident = to_snake_case(&opts.crate_name);
    if !is_valid_rust_ident(&crate_ident) {
        bail!("invalid crate name `{}`", opts.crate_name);
    }
    let snake = to_snake_case(&pascal);
    let base_path = opts
        .path
        .clone()
        .unwrap_or_else(|| format!("/{}", pluralize(&to_kebab_case(&pascal))));

    let operations = if opts.operations.is_empty() {
        vec![
            OperationKind::Get,
            OperationKind::GetCollection,
            OperationKind::Post,
            OperationKind::Delete,
        ]
    } else {
        opts.operations.clone()
    };

    let is_secured = opts
        .security
        .as_deref()
        .is_some_and(|rule| !rule.trim().is_empty());

    let RenderedTestBody {
        body: test_body,
        needs_json,
        needs_resource_import,
    } = render_test_body(&pascal, &base_path, &opts.fields, &operations, is_secured);

    let mut imports = String::new();
    if needs_json {
        imports.push_str("use serde_json::json;\n");
    }
    imports.push_str("use veyrheim::test::TestClient;\n");
    if needs_resource_import {
        let _ = writeln!(imports, "use {crate_ident}::{snake}::{pascal};");
    }

    let ensure_table = if opts.has_orm_entity {
        format!(
            "\n    {{\n\
             \x20       let schema = sea_orm::Schema::new(db.get_database_backend());\n\
             \x20       let mut stmt = schema.create_table_from_entity({crate_ident}::{snake}::entity::Entity);\n\
             \x20       stmt.if_not_exists();\n\
             \x20       sea_orm::ConnectionTrait::execute(&db, &stmt)\n\
             \x20           .await\n\
             \x20           .expect(\"create {snake} table\");\n\
             \x20   }}"
        )
    } else {
        String::new()
    };

    let contents = format!(
        r#"//! End-to-end JSON-LD / Hydra HTTP integration tests for `{pascal}`.

{imports}
#[tokio::test]
async fn {snake}_crud_and_hydra_round_trip() {{
    let _ = dotenvy::from_filename(".env.local");
    let _ = dotenvy::dotenv();
    let (database_url, temp_sqlite) = match std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
    {{
        Ok(url) if !url.trim().is_empty() && !url.trim().starts_with("sqlite:") => (url, None),
        _ => {{
            let path = std::env::temp_dir().join(format!(
                "{crate_ident}_{snake}_test_{{}}.sqlite",
                uuid::Uuid::now_v7()
            ));
            let url = format!("sqlite://{{}}?mode=rwc", path.display());
            (url, Some(path))
        }}
    }};
    let db = {crate_ident}::init_db(&database_url)
        .await
        .expect("init database");{ensure_table}
    let app = {crate_ident}::build_app(db).expect("build app");
    let client = TestClient::from_app(app);

{test_body}
    drop(client);
    if let Some(path) = temp_sqlite {{
        let _ = std::fs::remove_file(&path);
        for suffix in ["-wal", "-shm"] {{
            let _ = std::fs::remove_file(format!("{{}}{{suffix}}", path.display()));
        }}
    }}
}}
"#
    );

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}_http.rs")),
        contents,
    }])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_http_integration_test() {
        let files = generate_test_files(&MakeTestOptions {
            resource: "Article".to_owned(),
            crate_name: "demo-api".to_owned(),
            path: None,
            dir: PathBuf::from("tests"),
            fields: Vec::new(),
            operations: Vec::new(),
            security: None,
            has_orm_entity: false,
            force: false,
        })
        .unwrap();
        assert_eq!(files[0].relative_path, Path::new("article_http.rs"));
        syn::parse_file(&files[0].contents).expect("generated test must parse");
        assert!(
            files[0]
                .contents
                .contains("use veyrheim::test::TestClient;")
        );
        assert!(
            files[0]
                .contents
                .contains("use demo_api::article::Article;")
        );
        assert!(files[0].contents.contains(".post(\"/articles\""));
        assert!(files[0].contents.contains("dotenvy::dotenv()"));
        assert!(!files[0].contents.contains("sqlite::memory:"));
    }

    #[test]
    fn generates_field_aware_orm_and_secured_tests_without_unused_imports() {
        let fields = FieldSpec::parse_csv(
            "title:String,price:Decimal,in_stock:bool,notes:Option<String>,published_at:DateTime<Utc>,author:Iri<Author>",
        )
        .unwrap();
        let orm_files = generate_test_files(&MakeTestOptions {
            resource: "Product".to_owned(),
            crate_name: "shop-api".to_owned(),
            path: None,
            dir: PathBuf::from("tests"),
            fields: fields.clone(),
            operations: vec![OperationKind::Post, OperationKind::GetCollection],
            security: None,
            has_orm_entity: true,
            force: false,
        })
        .unwrap();
        let orm_src = &orm_files[0].contents;
        syn::parse_file(orm_src).expect("orm test must parse");
        assert!(orm_src.contains("create_table_from_entity(shop_api::product::entity::Entity)"));
        assert!(orm_src.contains("\"title\": \"Sample title\""));
        assert!(orm_src.contains("\"price\": \"10.00\""));
        assert!(orm_src.contains("\"in_stock\": true"));
        assert!(orm_src.contains("\"author\": \"/authors/01950000-0000-7000-8000-000000000001\""));
        assert!(!orm_src.contains("\"notes\""));
        assert!(!orm_src.contains("\"published_at\""));
        assert!(!orm_src.contains("let iri ="));

        let secured_files = generate_test_files(&MakeTestOptions {
            resource: "Secret".to_owned(),
            crate_name: "shop-api".to_owned(),
            path: None,
            dir: PathBuf::from("tests"),
            fields,
            operations: vec![OperationKind::GetCollection, OperationKind::Post],
            security: Some("is_granted('ROLE_ADMIN')".to_owned()),
            has_orm_entity: true,
            force: false,
        })
        .unwrap();
        let sec_src = &secured_files[0].contents;
        syn::parse_file(sec_src).expect("secured test must parse");
        assert!(sec_src.contains("matches!(resp.status().as_u16(), 401 | 403)"));
        assert!(!sec_src.contains("use serde_json::json;"));
        assert!(!sec_src.contains("use shop_api::secret::Secret;"));
    }
}

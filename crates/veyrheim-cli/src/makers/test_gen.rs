//! Generator for `veyrheim make:test`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{GeneratedFile, write_generated_files};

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

    Ok(MakeTestOptions {
        resource: resolved_resource,
        crate_name: resolved_crate_name,
        path: resolved_path,
        dir,
        force,
    })
}

/// Renders an end-to-end `veyrheim_test::TestClient` integration test without touching disk.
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

    let contents = format!(
        r#"//! End-to-end JSON-LD / Hydra HTTP integration tests for [`{pascal}`].

use serde_json::json;
use veyrheim_test::TestClient;
use {crate_ident}::{snake}::{pascal};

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
        .expect("init database");
    let app = {crate_ident}::build_app(db).expect("build app");
    let client = TestClient::from_app(app);

    let created = client
        .post("{base_path}", &json!({{ "name": "Sample {pascal}" }}))
        .await;
    created
        .assert_created()
        .assert_jsonld_content_type()
        .assert_matches_resource_schema::<{pascal}>();

    let iri = created.json()["@id"]
        .as_str()
        .expect("created resource @id")
        .to_owned();

    client
        .get("{base_path}")
        .await
        .assert_ok()
        .assert_matches_collection_schema::<{pascal}>();

    client
        .get(&iri)
        .await
        .assert_ok()
        .assert_matches_resource_schema::<{pascal}>();

    client.delete(&iri).await.assert_no_content();
    client.get(&iri).await.assert_hydra_error(404);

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

/// Writes the generated integration test file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_test(opts: &MakeTestOptions) -> Result<MakerOutput> {
    let files = generate_test_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let snake = to_snake_case(&to_pascal_case(&opts.resource));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Run `cargo test --test {snake}_http` to execute the suite."
        )],
    );
    Ok(output)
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
            force: false,
        })
        .unwrap();
        assert_eq!(files[0].relative_path, Path::new("article_http.rs"));
        assert!(files[0].contents.contains("use veyrheim_test::TestClient;"));
        assert!(
            files[0]
                .contents
                .contains("use demo_api::article::Article;")
        );
        assert!(files[0].contents.contains(".post(\"/articles\""));
        assert!(files[0].contents.contains("dotenvy::dotenv()"));
        assert!(!files[0].contents.contains("sqlite::memory:"));
    }
}

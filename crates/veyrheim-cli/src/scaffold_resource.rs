//! Scaffolding generator for `veyrheim make:resource`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::db::DbBackendKind;
use crate::db::migrations::render_migration_file;
use crate::db::schema_diff::render_create_table_sql_for_entity_source;
use crate::makers::field_wizard::{FieldWizardMode, prompt_fields_wizard};
use crate::makers::plan::FileEditPlan;
use crate::makers::plan_from_generated;
use crate::makers::seeder::{MakeSeederOptions, SeederFormat, generate_seeder_files};
use crate::makers::test_gen::{MakeTestOptions, generate_test_files};
use crate::makers::updater::parse_existing_struct_fields;
use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::theme::Theme;
use crate::wiring::WireItem;

/// Supported standard CRUD operations for `make:resource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    /// `GET /{collection}/{id}`
    Get,
    /// `GET /{collection}`
    GetCollection,
    /// `POST /{collection}`
    Post,
    /// `PUT /{collection}/{id}`
    Put,
    /// `PATCH /{collection}/{id}`
    Patch,
    /// `DELETE /{collection}/{id}`
    Delete,
}

impl OperationKind {
    /// All standard CRUD operations in canonical order.
    pub const ALL: [Self; 6] = [
        Self::Get,
        Self::GetCollection,
        Self::Post,
        Self::Put,
        Self::Patch,
        Self::Delete,
    ];

    /// Parses a comma-separated list of operation names.
    ///
    /// # Errors
    ///
    /// Returns an error if any token is unknown or the list is empty.
    pub fn parse_csv(csv: &str) -> Result<Vec<Self>> {
        let mut ops = Vec::new();
        for token in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let op = match token.to_ascii_lowercase().as_str() {
                "get" => Self::Get,
                "get_collection" | "collection" | "list" => Self::GetCollection,
                "post" | "create" => Self::Post,
                "put" | "replace" => Self::Put,
                "patch" | "update" => Self::Patch,
                "delete" | "remove" => Self::Delete,
                other => bail!(
                    "unknown operation `{other}`; expected one of: get, get_collection, post, put, patch, delete"
                ),
            };
            if !ops.contains(&op) {
                ops.push(op);
            }
        }
        if ops.is_empty() {
            bail!("at least one operation must be specified");
        }
        Ok(ops)
    }
}

/// A parsed resource field specification (`name:Type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSpec {
    /// Rust `snake_case` field name.
    pub name: String,
    /// Rust type expression (e.g. `String`, `Option<String>`, `i32`).
    pub rust_type: String,
}

impl FieldSpec {
    /// Parses a comma-separated field list such as `title:String,pages:i32,summary:Option<String>`.
    ///
    /// # Errors
    ///
    /// Returns an error if a field lacks `:Type` or has an invalid Rust field name.
    pub fn parse_csv(csv: &str) -> Result<Vec<Self>> {
        let mut fields = Vec::new();
        for raw in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let Some((name, ty)) = raw.split_once(':') else {
                bail!("invalid field `{raw}`; expected `name:Type` (e.g. `title:String`)");
            };
            let name = to_snake_case(name.trim());
            let ty = ty.trim();
            if !is_valid_rust_ident(&name) {
                bail!("invalid Rust field identifier `{name}`");
            }
            if name == "id" {
                bail!("field `id` is generated automatically; omit it from --fields");
            }
            if ty.is_empty() {
                bail!("missing Rust type for field `{name}`");
            }
            fields.push(Self {
                name,
                rust_type: ty.to_owned(),
            });
        }
        Ok(fields)
    }

    fn is_string(&self) -> bool {
        self.rust_type == "String"
    }

    /// Returns `true` if this field's Rust type is `Option<...>`.
    #[must_use]
    pub fn is_option(&self) -> bool {
        self.rust_type.starts_with("Option<") && self.rust_type.ends_with('>')
    }

    /// Returns the inner Rust type if wrapped in `Option<T>`, or the full type otherwise.
    pub fn inner_type(&self) -> &str {
        self.rust_type
            .strip_prefix("Option<")
            .and_then(|rest| rest.strip_suffix('>'))
            .map_or(self.rust_type.as_str(), str::trim)
    }

    /// Returns the inner resource type if this field is `Iri<T>`.
    pub fn iri_target(&self) -> Option<&str> {
        self.rust_type
            .strip_prefix("Iri<")
            .and_then(|rest| rest.strip_suffix('>'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Returns the inner resource type if this field is `Option<Iri<T>>`.
    pub fn option_iri_target(&self) -> Option<&str> {
        if !self.is_option() {
            return None;
        }
        self.inner_type()
            .strip_prefix("Iri<")
            .and_then(|rest| rest.strip_suffix('>'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Returns `true` if this field is `Option<Iri<T>>`.
    pub fn is_option_iri(&self) -> bool {
        self.option_iri_target().is_some()
    }

    /// Returns the target resource type for either `Iri<T>` or `Option<Iri<T>>`.
    pub fn any_iri_target(&self) -> Option<&str> {
        self.iri_target().or_else(|| self.option_iri_target())
    }

    /// Returns `true` if this field is `Embedded<T>` (or `Option<Embedded<T>>`).
    pub fn is_embedded(&self) -> bool {
        self.embedded_target().is_some()
    }

    /// Returns the target resource type for `Embedded<T>` or `Option<Embedded<T>>`.
    pub fn embedded_target(&self) -> Option<&str> {
        self.inner_type()
            .strip_prefix("Embedded<")
            .and_then(|rest| rest.strip_suffix('>'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Returns the target resource type for any `Iri<T>` or `Embedded<T>` relation field.
    pub fn any_relation_target(&self) -> Option<&str> {
        self.any_iri_target().or_else(|| self.embedded_target())
    }

    /// Returns `true` if this field is `DateTime<Utc>`.
    pub fn is_datetime(&self) -> bool {
        self.rust_type == "DateTime<Utc>" || self.rust_type == "chrono::DateTime<chrono::Utc>"
    }

    /// Returns `true` if this field requires `chrono::{DateTime, Utc}` (including `Option<DateTime<Utc>>`).
    pub fn needs_chrono_datetime(&self) -> bool {
        matches!(
            self.inner_type(),
            "DateTime<Utc>" | "chrono::DateTime<chrono::Utc>"
        )
    }

    /// Returns `true` if this field is `NaiveDate`.
    pub fn is_naive_date(&self) -> bool {
        matches!(self.rust_type.as_str(), "NaiveDate" | "chrono::NaiveDate")
    }

    /// Returns `true` if this field requires `chrono::NaiveDate` (including `Option<NaiveDate>`).
    pub fn needs_chrono_naive_date(&self) -> bool {
        matches!(self.inner_type(), "NaiveDate" | "chrono::NaiveDate")
    }

    /// Returns `true` if this field is `Decimal`.
    pub fn is_decimal(&self) -> bool {
        self.rust_type == "Decimal" || self.rust_type == "rust_decimal::Decimal"
    }

    /// Returns `true` if this field requires `rust_decimal::Decimal` (including `Option<Decimal>`).
    pub fn needs_decimal(&self) -> bool {
        matches!(self.inner_type(), "Decimal" | "rust_decimal::Decimal")
    }

    /// Returns `true` if this field is `serde_json::Value` (or `Option<serde_json::Value>`).
    pub fn is_json_value(&self) -> bool {
        matches!(self.inner_type(), "serde_json::Value" | "Value")
    }

    /// Returns `true` if this field is `bool`.
    pub fn is_bool(&self) -> bool {
        self.rust_type == "bool"
    }

    /// Returns `true` if this field is a standard integer type (`i32`, `i64`, `u32`, `u64`).
    pub fn is_integer(&self) -> bool {
        matches!(self.rust_type.as_str(), "i32" | "i64" | "u32" | "u64")
    }

    /// Returns the ORM column field name (appending `_id` for `Iri<T>` and `Option<Iri<T>>` fields).
    pub fn orm_column_name(&self) -> String {
        if self.any_iri_target().is_some() {
            format!("{}_id", self.name)
        } else {
            self.name.clone()
        }
    }

    /// Returns the ORM column Rust type (`Uuid` for `Iri<T>`, `Option<Uuid>` for `Option<Iri<T>>`,
    /// otherwise `rust_type`).
    pub fn orm_column_type(&self) -> &str {
        if self.iri_target().is_some() {
            "Uuid"
        } else if self.is_option_iri() {
            "Option<Uuid>"
        } else {
            &self.rust_type
        }
    }
}

/// Default values used when resolving [`MakeResourceOptions`] interactively.
#[derive(Debug, Clone)]
pub struct ResourcePromptDefaults {
    /// Default target directory (usually `src`).
    pub dir: PathBuf,
    /// Default operations.
    pub operations: Vec<OperationKind>,
}

impl Default for ResourcePromptDefaults {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("src"),
            operations: OperationKind::ALL.to_vec(),
        }
    }
}

/// Companion artifacts generated alongside a new resource slice in `veyrheim make:resource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceCompanions {
    /// Generate a dialect-accurate SQL migration under `migrations/`.
    pub migration: bool,
    /// Generate a field-aware SQL seeder under `seeds/`.
    pub seeder: bool,
    /// Generate an HTTP integration test under `tests/`.
    pub test: bool,
}

impl Default for ResourceCompanions {
    fn default() -> Self {
        Self {
            migration: true,
            seeder: true,
            test: true,
        }
    }
}

impl ResourceCompanions {
    /// Returns a [`ResourceCompanions`] with all companion artifacts disabled.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            migration: false,
            seeder: false,
            test: false,
        }
    }

    /// Returns `true` if at least one companion artifact is enabled.
    #[must_use]
    pub const fn any(self) -> bool {
        self.migration || self.seeder || self.test
    }

    /// Returns a human-readable yes/no confirmation label for the enabled companion artifacts.
    #[must_use]
    pub fn prompt_label(self) -> String {
        let mut parts = Vec::new();
        if self.migration {
            parts.push("migration");
        }
        if self.seeder {
            parts.push("seeder");
        }
        if self.test {
            parts.push("integration tests");
        }
        match parts.as_slice() {
            [] => "Create companion files?".to_owned(),
            [a] => format!("Create {a}?"),
            [a, b] => format!("Create {a} and {b}?"),
            [a, b, c] => format!("Create {a}, {b}, and {c}?"),
            _ => unreachable!(),
        }
    }
}

/// Outcome of [`resolve_resource_wizard`]: either scaffold a brand-new resource or add fields
/// to an existing resource slice.
#[derive(Debug, Clone)]
pub enum ResourceResolution {
    /// Scaffold a new resource vertical slice.
    Create {
        /// Resolved resource generation options.
        opts: MakeResourceOptions,
        /// Optional resource-level `security` expression.
        security: Option<String>,
        /// Companion artifacts (migration, seeder, integration test) to scaffold alongside the
        /// resource slice.
        companions: ResourceCompanions,
    },
    /// Add new fields to an existing resource slice in place.
    Update {
        /// Existing resource name in `PascalCase`.
        name: String,
        /// Parent source directory containing `<snake>/mod.rs`.
        dir: PathBuf,
        /// Newly requested fields to append.
        new_fields: Vec<FieldSpec>,
    },
}

/// Project-aware interactive wizard for `veyrheim make:resource`.
///
/// Detects existing `<dir>/<snake>/mod.rs` when `!force` and enters Update mode to add fields
/// in place. Otherwise guides through operations, field-by-field wizard, security expression,
/// and companion artifact selection with autocomplete from `index`.
///
/// # Errors
///
/// Returns an error if required values are missing, validation fails, or reading an existing
/// resource file fails.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn resolve_resource_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    theme: Theme,
    name: Option<String>,
    path: Option<String>,
    dir: PathBuf,
    operations: Option<String>,
    fields: Option<String>,
    security: Option<String>,
    requested_companions: ResourceCompanions,
    force: bool,
) -> Result<ResourceResolution> {
    let resource_suggestions = index.resource_names();
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid Rust resource identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Resource name (PascalCase, e.g. Article)")
                .placeholder("Article")
                .suggestions(&resource_suggestions)
                .validator(&validator),
        )?
    };

    let pascal = to_pascal_case(&resolved_name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid resource name `{resolved_name}`");
    }
    let snake = to_snake_case(&pascal);
    let existing_mod = dir.join(&snake).join("mod.rs");

    if !force && existing_mod.exists() {
        prompter.print_note(&format!(
            "Resource `{pascal}` already exists! Let's add new fields."
        ));
        let source = fs::read_to_string(&existing_mod)
            .with_context(|| format!("failed to read `{}`", existing_mod.display()))?;
        let existing_fields = parse_existing_struct_fields(&source, "ApiResource")
            .unwrap_or_else(|_| vec!["id".to_owned()]);
        let new_fields = match fields {
            Some(csv) => FieldSpec::parse_csv(&csv)?,
            None => prompt_fields_wizard(
                prompter,
                index,
                &existing_fields,
                FieldWizardMode::Resource,
                theme,
            )?,
        };
        return Ok(ResourceResolution::Update {
            name: pascal,
            dir,
            new_fields,
        });
    }

    let resolved_ops = match operations {
        Some(csv) => OperationKind::parse_csv(&csv)?,
        None if prompter.is_interactive() => {
            let choices = ["get", "get_collection", "post", "put", "patch", "delete"];
            let selected = prompter.multi_select("Operations", &choices, &[0, 1, 2, 3, 4, 5])?;
            let ops: Vec<OperationKind> = selected
                .into_iter()
                .filter_map(|i| OperationKind::ALL.get(i).copied())
                .collect();
            if ops.is_empty() {
                bail!("at least one operation must be selected");
            }
            ops
        }
        None => OperationKind::ALL.to_vec(),
    };

    let resolved_fields = match fields {
        Some(csv) => FieldSpec::parse_csv(&csv)?,
        None => prompt_fields_wizard(
            prompter,
            index,
            &["id".to_owned()],
            FieldWizardMode::Resource,
            theme,
        )?,
    };

    let resolved_security = match security {
        Some(rule) => {
            let trimmed = rule.trim().to_owned();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        None if prompter.is_interactive() => {
            let sec_suggestions: Vec<String> = index
                .security_attributes
                .iter()
                .map(|attr| format!("is_granted('{attr}')"))
                .collect();
            let rule = prompter.text_with_options(
                TextPrompt::new("Optional security rule (blank for public)")
                    .default("")
                    .placeholder("is_granted('ROLE_USER')")
                    .suggestions(&sec_suggestions),
            )?;
            let trimmed = rule.trim().to_owned();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        None => None,
    };

    let resolved_companions = if requested_companions.any() {
        if prompter.confirm(&requested_companions.prompt_label(), true)? {
            requested_companions
        } else {
            ResourceCompanions::none()
        }
    } else {
        ResourceCompanions::none()
    };

    let resolved_path = path.or_else(|| {
        detect_config_api_prefix(index.project_root.as_deref().or_else(|| dir.parent())).map(
            |prefix| {
                let plural_kebab = pluralize(&to_kebab_case(&pascal));
                format!("{}/{plural_kebab}", prefix.trim_end_matches('/'))
            },
        )
    });

    Ok(ResourceResolution::Create {
        opts: MakeResourceOptions {
            name: pascal,
            path: resolved_path,
            dir,
            operations: resolved_ops,
            fields: resolved_fields,
            force,
        },
        security: resolved_security,
        companions: resolved_companions,
    })
}

fn detect_config_api_prefix(project_root: Option<&Path>) -> Option<String> {
    let root = project_root?;
    let raw = fs::read_to_string(root.join("config/veyrheim.toml")).ok()?;
    let table: toml::Table = toml::from_str(&raw).ok()?;
    let prefix = table
        .get("app")?
        .as_table()?
        .get("prefix")?
        .as_str()?
        .trim();
    if prefix.is_empty() || prefix == "/" {
        None
    } else if prefix.starts_with('/') {
        Some(prefix.to_owned())
    } else {
        Some(format!("/{prefix}"))
    }
}

/// Builds a [`FileEditPlan`] for scaffolding a new resource vertical slice and optionally
/// wiring it into `<opts.dir>/lib.rs`.
///
/// # Errors
///
/// Returns an error if the resource name is invalid or `lib.rs` cannot be read for wiring.
pub fn plan_new_resource(
    opts: &MakeResourceOptions,
    security: Option<&str>,
    no_wire: bool,
) -> Result<FileEditPlan> {
    let project_root = opts
        .dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    plan_new_resource_with_companions(
        opts,
        security,
        no_wire,
        ResourceCompanions::none(),
        project_root,
        "my_api",
        DbBackendKind::Sqlite,
    )
}

/// Builds a [`FileEditPlan`] for scaffolding a new resource vertical slice, optionally wiring it
/// into `<opts.dir>/lib.rs`, and staging any enabled companion artifacts (SQL migration, SQL
/// seeder, and HTTP integration test).
///
/// # Errors
///
/// Returns an error if the resource name is invalid, entity SQL generation fails, or `lib.rs`
/// cannot be read for wiring.
pub fn plan_new_resource_with_companions(
    opts: &MakeResourceOptions,
    security: Option<&str>,
    no_wire: bool,
    companions: ResourceCompanions,
    project_root: &Path,
    crate_name: &str,
    db_backend: DbBackendKind,
) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(&opts.name);
    let snake = to_snake_case(&pascal);
    let plural_snake = pluralize(&snake);
    let files = generate_resource_files_with_security(opts, security)?;
    let wire_item = WireItem::Resource {
        mod_name: snake.clone(),
        struct_name: pascal.clone(),
    };

    let effective_fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "name".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let mut plan = plan_from_generated(
        format!("Create resource `{pascal}`"),
        &opts.dir,
        &files,
        Some((&opts.dir, &wire_item, no_wire)),
        &[],
    )?;

    if companions.migration
        && let Some(entity_file) = files
            .iter()
            .find(|f| f.relative_path == Path::new(&snake).join("entity/mod.rs"))
    {
        let (up_sql, down_sql) =
            render_create_table_sql_for_entity_source(&entity_file.contents, db_backend)?;
        let (mig_path, mig_sql) = render_migration_file(
            &project_root.join("migrations"),
            &format!("create_{plural_snake}"),
            Some(&up_sql),
            Some(&down_sql),
        )?;
        plan.add_create(mig_path, mig_sql);
    }

    if companions.seeder {
        let seeder_files = generate_seeder_files(&MakeSeederOptions {
            name: pascal.clone(),
            table: Some(plural_snake),
            format: SeederFormat::Sql,
            project_dir: project_root.to_path_buf(),
            timestamp: None,
            fields: effective_fields.clone(),
            db_backend: Some(db_backend),
            force: opts.force,
        })?;
        plan.add_generated_files(project_root, &seeder_files);
    }

    if companions.test {
        let tests_dir = project_root.join("tests");
        let test_files = generate_test_files(&MakeTestOptions {
            resource: pascal.clone(),
            crate_name: crate_name.to_owned(),
            path: opts.path.clone(),
            dir: tests_dir.clone(),
            fields: effective_fields,
            operations: opts.operations.clone(),
            security: security.map(ToOwned::to_owned),
            has_orm_entity: true,
            force: opts.force,
        })?;
        plan.add_generated_files(&tests_dir, &test_files);
    }

    if companions.migration {
        plan.add_next_step(
            "Run `veyrheim migrations:migrate` to apply the generated SQL migration.",
        );
    } else {
        plan.add_next_step(
            "Run `veyrheim migrations:diff` to generate a SQL migration for the new entity.",
        );
    }
    if companions.seeder {
        plan.add_next_step("Run `veyrheim db:seed` to load the generated seed data.");
    }
    if companions.test {
        plan.add_next_step("Run `cargo test` to execute the generated HTTP integration tests.");
    } else {
        plan.add_next_step(format!(
            "Run `veyrheim make:test {pascal}` to scaffold HTTP integration tests."
        ));
    }

    Ok(plan)
}

/// Configuration for `veyrheim make:resource`.
#[derive(Debug, Clone)]
pub struct MakeResourceOptions {
    /// `PascalCase` resource name (e.g. `Article`).
    pub name: String,
    /// Optional explicit base route path (defaults to `/<plural-kebab-name>`).
    pub path: Option<String>,
    /// Parent directory where `<snake_name>/` will be created (defaults to `src`).
    pub dir: PathBuf,
    /// Selected CRUD operations.
    pub operations: Vec<OperationKind>,
    /// Non-ID resource properties.
    pub fields: Vec<FieldSpec>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// A file generated in memory prior to writing to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFile {
    /// Path relative to the generation root.
    pub relative_path: PathBuf,
    /// UTF-8 file contents.
    pub contents: String,
}

/// Renders all files for a new resource vertical slice without touching disk.
///
/// # Errors
///
/// Returns an error if the resource name is not a valid Rust identifier.
pub fn generate_resource_files(opts: &MakeResourceOptions) -> Result<Vec<GeneratedFile>> {
    generate_resource_files_with_security(opts, None)
}

/// Renders all files for a new resource vertical slice with an optional resource-level `security`
/// rule (e.g. `is_granted('ROLE_USER')`).
///
/// # Errors
///
/// Returns an error if the resource name is not a valid Rust identifier.
pub fn generate_resource_files_with_security(
    opts: &MakeResourceOptions,
    security: Option<&str>,
) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid resource name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let plural_kebab = pluralize(&to_kebab_case(&pascal));
    let plural_snake = pluralize(&snake);
    let base_path = opts
        .path
        .clone()
        .unwrap_or_else(|| format!("/{plural_kebab}"));
    let fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "name".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let root = PathBuf::from(&snake);
    let files = vec![
        GeneratedFile {
            relative_path: root.join("mod.rs"),
            contents: render_resource_mod(&pascal, &snake, &base_path, opts, &fields, security),
        },
        GeneratedFile {
            relative_path: root.join("entity/mod.rs"),
            contents: render_orm_entity(&pascal, &plural_snake, &fields),
        },
        GeneratedFile {
            relative_path: root.join("mapper/mod.rs"),
            contents: render_orm_mapper(&pascal, &snake, opts, &fields),
        },
    ];

    Ok(files)
}

/// Generates and writes a vertical resource slice to disk under `opts.dir`.
///
/// Returns the list of written file paths.
///
/// # Errors
///
/// Returns an error if validation fails, a target file already exists (without `--force`), or
/// writing fails.
pub fn create_resource(opts: &MakeResourceOptions) -> Result<Vec<PathBuf>> {
    create_resource_with_security(opts, None)
}

/// Generates and writes a vertical resource slice with an optional resource-level `security` rule.
///
/// # Errors
///
/// Returns an error if validation fails, a target file already exists (without `--force`), or
/// writing fails.
pub fn create_resource_with_security(
    opts: &MakeResourceOptions,
    security: Option<&str>,
) -> Result<Vec<PathBuf>> {
    let files = generate_resource_files_with_security(opts, security)?;
    write_generated_files(&opts.dir, &files, opts.force)
}

/// Writes `files` rooted at `base_dir`, refusing to overwrite existing files unless `force` is
/// `true`.
///
/// # Errors
///
/// Returns an error on pre-existing files (when `!force`) or filesystem I/O errors.
pub fn write_generated_files(
    base_dir: &Path,
    files: &[GeneratedFile],
    force: bool,
) -> Result<Vec<PathBuf>> {
    if !force {
        for file in files {
            let full = base_dir.join(&file.relative_path);
            if full.exists() {
                bail!(
                    "refusing to overwrite existing file `{}` (pass --force to overwrite)",
                    full.display()
                );
            }
        }
    }

    let mut written = Vec::with_capacity(files.len());
    for file in files {
        let full = base_dir.join(&file.relative_path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create directory `{}`", parent.display()))?;
        }
        fs::write(&full, &file.contents)
            .with_context(|| format!("write generated file `{}`", full.display()))?;
        written.push(full);
    }
    Ok(written)
}

fn has_item_provider(ops: &[OperationKind]) -> bool {
    ops.iter().any(|op| {
        matches!(
            op,
            OperationKind::Get | OperationKind::Put | OperationKind::Patch | OperationKind::Delete
        )
    })
}

fn has_collection_provider(ops: &[OperationKind]) -> bool {
    ops.contains(&OperationKind::GetCollection)
}

fn has_create(ops: &[OperationKind]) -> bool {
    ops.contains(&OperationKind::Post)
}

fn has_update(ops: &[OperationKind]) -> bool {
    ops.iter()
        .any(|op| matches!(op, OperationKind::Put | OperationKind::Patch))
}

fn has_delete(ops: &[OperationKind]) -> bool {
    ops.contains(&OperationKind::Delete)
}

fn render_resource_mod(
    pascal: &str,
    snake: &str,
    base_path: &str,
    opts: &MakeResourceOptions,
    fields: &[FieldSpec],
    security: Option<&str>,
) -> String {
    let want_provider =
        has_item_provider(&opts.operations) || has_collection_provider(&opts.operations);
    let want_mutable = has_create(&opts.operations) || has_update(&opts.operations);
    let want_delete_only = !want_mutable && has_delete(&opts.operations);

    let mut s = format!("//! `{pascal}` resource slice: API contract, ORM entity, and mapper.\n\n");
    s.push_str("pub mod entity;\npub mod mapper;\n\n");
    append_resource_imports(
        &mut s,
        pascal,
        fields,
        want_provider,
        want_mutable,
        want_delete_only,
    );

    let _ = writeln!(s, "/// Public API contract for `{pascal}`.");
    s.push_str("#[api_resource(\n");
    let _ = writeln!(s, "    path = \"{base_path}\",");
    let _ = writeln!(s, "    description = \"{pascal} API resource.\",");
    if want_provider && want_mutable {
        s.push_str("    orm,\n");
    } else if want_provider && want_delete_only {
        s.push_str("    orm = \"read\",\n");
        let _ = writeln!(s, "    processor = OrmDeleteProcessor<{pascal}>,");
    } else if want_provider {
        s.push_str("    orm = \"read\",\n");
    } else if want_mutable {
        let _ = writeln!(s, "    processor = OrmProcessor<{pascal}>,");
    } else if want_delete_only {
        let _ = writeln!(s, "    processor = OrmDeleteProcessor<{pascal}>,");
    }
    if let Some(rule) = security.filter(|r| !r.trim().is_empty()) {
        let escaped = rule.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(s, "    security = \"{escaped}\",");
    }
    s.push_str("    operations(\n");
    for op in &opts.operations {
        let line = match op {
            OperationKind::Get => "get",
            OperationKind::GetCollection => "get_collection",
            OperationKind::Post => "post",
            OperationKind::Put => "put",
            OperationKind::Patch => "patch",
            OperationKind::Delete => "delete",
        };
        let _ = writeln!(s, "        {line},");
    }
    s.push_str("    ),\n)]\n");
    let _ = writeln!(s, "pub struct {pascal} {{");
    let _ = writeln!(
        s,
        "    /// Canonical UUID v7 `{snake}` identifier.\n    pub id: Uuid,"
    );
    for field in fields {
        s.push('\n');
        s.push_str(&render_resource_field(field));
    }
    s.push_str("}\n");
    s
}

fn append_resource_imports(
    s: &mut String,
    pascal: &str,
    fields: &[FieldSpec],
    want_provider: bool,
    want_mutable: bool,
    want_delete_only: bool,
) {
    let needs_chrono_dt = fields.iter().any(FieldSpec::needs_chrono_datetime);
    let needs_chrono_date = fields.iter().any(FieldSpec::needs_chrono_naive_date);
    match (needs_chrono_dt, needs_chrono_date) {
        (true, true) => s.push_str("use chrono::{DateTime, NaiveDate, Utc};\n"),
        (true, false) => s.push_str("use chrono::{DateTime, Utc};\n"),
        (false, true) => s.push_str("use chrono::NaiveDate;\n"),
        (false, false) => {}
    }
    if fields.iter().any(FieldSpec::needs_decimal) {
        s.push_str("use rust_decimal::Decimal;\n");
    }
    s.push_str("use uuid::Uuid;\n");

    let mut orm_imports = Vec::new();
    if want_delete_only {
        orm_imports.push("OrmDeleteProcessor");
    }
    if want_mutable && !want_provider {
        orm_imports.push("OrmProcessor");
    }
    if orm_imports.len() == 1 {
        let _ = writeln!(s, "use veyrheim::orm::{};", orm_imports[0]);
    } else if !orm_imports.is_empty() {
        let _ = writeln!(s, "use veyrheim::orm::{{{}}};", orm_imports.join(", "));
    }

    let mut veyrheim_imports = Vec::new();
    if fields.iter().any(FieldSpec::is_embedded) {
        veyrheim_imports.push("Embedded");
    }
    if fields.iter().any(|f| f.any_iri_target().is_some()) {
        veyrheim_imports.push("Iri");
    }
    veyrheim_imports.push("api_resource");
    if veyrheim_imports.len() == 1 {
        s.push_str("use veyrheim::api_resource;\n\n");
    } else {
        let _ = writeln!(s, "use veyrheim::{{{}}};\n", veyrheim_imports.join(", "));
    }

    let mut target_imports: Vec<String> = fields
        .iter()
        .filter_map(FieldSpec::any_relation_target)
        .filter(|target| *target != pascal && !target.contains("::"))
        .map(ToOwned::to_owned)
        .collect();
    target_imports.sort();
    target_imports.dedup();
    if !target_imports.is_empty() {
        for target in &target_imports {
            let target_snake = to_snake_case(target);
            let _ = writeln!(s, "use crate::{target_snake}::{target};");
        }
        s.push('\n');
    }
}

pub(crate) fn render_resource_field(field: &FieldSpec) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "    /// `{}` property.", field.name);
    if field.iri_target().is_some() {
        s.push_str("    #[api(read, write, filter(exact))]\n");
    } else if field.is_option_iri() {
        s.push_str("    #[api(read, write, filter(exists))]\n");
    } else if field.is_embedded() || field.is_json_value() {
        s.push_str("    #[api(read, write)]\n");
    } else if field.is_datetime() || field.is_naive_date() {
        s.push_str("    #[api(read, filter(date), sortable)]\n");
    } else if field.is_decimal() {
        s.push_str("    #[api(read, write, filter(range), sortable)]\n");
    } else if field.is_bool() {
        s.push_str("    #[api(read, write, filter(boolean))]\n");
    } else if field.is_integer() {
        s.push_str("    #[api(read, write, filter(numeric), sortable)]\n");
    } else if field.is_string() {
        s.push_str(
            "    #[api(read, write, filter(search = \"partial\", case_insensitive), sortable)]\n",
        );
        s.push_str("    #[garde(length(min = 1))]\n");
    } else if field.is_option() {
        s.push_str("    #[api(read, write, filter(exists))]\n");
    } else {
        s.push_str("    #[api(read, write, sortable)]\n");
    }
    let _ = writeln!(s, "    pub {}: {},", field.name, field.rust_type);
    s
}

fn render_orm_entity(pascal: &str, table_name: &str, fields: &[FieldSpec]) -> String {
    let mut s = format!("//! ORM entity for the `{table_name}` table.\n\n");
    let needs_dt = fields.iter().any(FieldSpec::needs_chrono_datetime);
    let needs_date = fields.iter().any(FieldSpec::needs_chrono_naive_date);
    match (needs_dt, needs_date) {
        (true, true) => s.push_str("use chrono::{DateTime, NaiveDate, Utc};\n"),
        (true, false) => s.push_str("use chrono::{DateTime, Utc};\n"),
        (false, true) => s.push_str("use chrono::NaiveDate;\n"),
        (false, false) => {}
    }
    if fields.iter().any(FieldSpec::needs_decimal) {
        s.push_str("use rust_decimal::Decimal;\n");
    }
    s.push_str("use sea_orm::entity::prelude::*;\n\n");
    let _ = writeln!(
        s,
        "/// Database row model for [`super::{pascal}`].\n#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]\n#[sea_orm(table_name = \"{table_name}\")]\npub struct Model {{"
    );
    s.push_str(
        "    /// Time-ordered UUID v7 primary key.\n    #[sea_orm(primary_key, auto_increment = false)]\n    pub id: Uuid,\n",
    );
    for field in fields {
        let col_name = field.orm_column_name();
        let col_type = field.orm_column_type();
        let _ = writeln!(s, "    /// `{col_name}` column.");
        if field.needs_decimal() {
            s.push_str("    #[sea_orm(column_type = \"Decimal(Some((19, 4)))\")]\n");
        }
        let _ = writeln!(s, "    pub {col_name}: {col_type},");
    }
    s.push_str("}\n\n");
    let _ = writeln!(s, "/// Relations for `{table_name}`.");
    s.push_str("#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]\n");
    s.push_str("pub enum Relation {}\n\nimpl ActiveModelBehavior for ActiveModel {}\n");
    s
}

fn render_orm_mapper(
    pascal: &str,
    snake: &str,
    opts: &MakeResourceOptions,
    fields: &[FieldSpec],
) -> String {
    let want_mutable = has_create(&opts.operations) || has_update(&opts.operations);
    let has_iri = fields.iter().any(|f| f.any_iri_target().is_some());
    let needs_utc_now = want_mutable && fields.iter().any(FieldSpec::is_datetime);

    let mut s = format!("//! Explicit mapping between ORM models/columns and [`{pascal}`].\n\n");
    if needs_utc_now {
        s.push_str("use chrono::Utc;\n");
    }
    if want_mutable {
        s.push_str("use sea_orm::ActiveValue::Set;\n");
        s.push_str("use uuid::Uuid;\n");
        s.push_str("use veyrheim::orm::{OrmMutableResource, OrmResource};\n");
        if has_iri {
            s.push_str("use veyrheim::{ApiError, Iri};\n\n");
        } else {
            s.push_str("use veyrheim::ApiError;\n\n");
        }
    } else {
        s.push_str("use veyrheim::orm::OrmResource;\n");
        if has_iri {
            s.push_str("use veyrheim::Iri;\n\n");
        } else {
            s.push('\n');
        }
    }

    let _ = writeln!(s, "use super::{{{pascal}, {pascal}Filterable, entity}};\n");

    let _ = writeln!(
        s,
        "/// Maps an ORM [`entity::Model`] into a [`{pascal}`] API resource.\npub fn to_{snake}(model: entity::Model) -> {pascal} {{\n    {pascal} {{\n        id: model.id,"
    );
    for field in fields {
        if field.iri_target().is_some() {
            let col = field.orm_column_name();
            let _ = writeln!(
                s,
                "        {name}: Iri::from_id(model.{col}),",
                name = field.name
            );
        } else if field.is_option_iri() {
            let col = field.orm_column_name();
            let _ = writeln!(
                s,
                "        {name}: model.{col}.map(Iri::from_id),",
                name = field.name
            );
        } else {
            let _ = writeln!(s, "        {name}: model.{name},", name = field.name);
        }
    }
    let _ = writeln!(
        s,
        "    }}\n}}\n\n/// Exhaustive compile-time mapping from [`{pascal}Filterable`] to ORM columns.\npub const fn {snake}_column(prop: {pascal}Filterable) -> entity::Column {{\n    match prop {{"
    );
    for field in fields {
        if field.is_embedded() || field.is_json_value() {
            continue;
        }
        let variant = to_pascal_case(&field.name);
        let col_variant = to_pascal_case(&field.orm_column_name());
        let _ = writeln!(
            s,
            "        {pascal}Filterable::{variant} => entity::Column::{col_variant},"
        );
    }
    let _ = writeln!(
        s,
        "    }}\n}}\n\nimpl OrmResource for {pascal} {{\n    type Entity = entity::Entity;\n    type FilterColumn = entity::Column;\n\n    fn column(prop: {pascal}Filterable) -> entity::Column {{\n        {snake}_column(prop)\n    }}\n\n    fn from_model(model: entity::Model) -> Self {{\n        to_{snake}(model)\n    }}\n}}"
    );

    if want_mutable {
        append_orm_mutable_impl(&mut s, pascal, fields);
    }

    s
}

fn append_orm_mutable_impl(s: &mut String, pascal: &str, fields: &[FieldSpec]) {
    let mut create_fields = String::new();
    let mut update_fields = String::new();
    for field in fields {
        if field.iri_target().is_some() {
            let col = field.orm_column_name();
            let line = format!("            {col}: Set(self.{}.into_id()),\n", field.name);
            create_fields.push_str(&line);
            update_fields.push_str(&line);
        } else if field.is_option_iri() {
            let col = field.orm_column_name();
            let line = format!(
                "            {col}: Set(self.{}.map(Iri::into_id)),\n",
                field.name
            );
            create_fields.push_str(&line);
            update_fields.push_str(&line);
        } else if field.is_datetime() {
            let _ = writeln!(
                create_fields,
                "            {name}: Set(Utc::now()),",
                name = field.name
            );
            let _ = writeln!(
                update_fields,
                "            {name}: Set(self.{name}),",
                name = field.name
            );
        } else {
            let line = format!("            {name}: Set(self.{name}),\n", name = field.name);
            create_fields.push_str(&line);
            update_fields.push_str(&line);
        }
    }

    let _ = write!(
        s,
        r"
impl OrmMutableResource for {pascal} {{
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {{
        Ok(entity::ActiveModel {{
            id: Set(Uuid::now_v7()),
{create_fields}        }})
    }}

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {{
        Ok(entity::ActiveModel {{
            id: Set(id),
{update_fields}        }})
    }}
}}
"
    );
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::prompt::{IoPrompter, NonInteractivePrompter};

    use super::*;

    #[test]
    fn generates_rich_veyrheim_types_for_contract_entity_mapper_and_processors() {
        let fields = FieldSpec::parse_csv(
            "author:Iri<Author>,tag:Embedded<Tag>,published_at:DateTime<Utc>,price:Decimal,in_stock:bool,pages:i32",
        )
        .unwrap();

        let opts = MakeResourceOptions {
            name: "Book".to_owned(),
            path: None,
            dir: PathBuf::from("src"),
            operations: OperationKind::ALL.to_vec(),
            fields,
            force: false,
        };

        let files =
            generate_resource_files_with_security(&opts, Some("is_granted('ROLE_USER')")).unwrap();

        let mod_rs = &files
            .iter()
            .find(|f| f.relative_path == Path::new("book/mod.rs"))
            .unwrap()
            .contents;
        assert!(mod_rs.contains("use chrono::{DateTime, Utc};"));
        assert!(mod_rs.contains("use rust_decimal::Decimal;"));
        assert!(mod_rs.contains("use uuid::Uuid;"));
        assert!(mod_rs.contains("pub id: Uuid,"));
        assert!(mod_rs.contains("use veyrheim::{Embedded, Iri, api_resource};"));
        assert!(mod_rs.contains("security = \"is_granted('ROLE_USER')\","));
        assert!(
            mod_rs.contains("#[api(read, write, filter(exact))]\n    pub author: Iri<Author>,")
        );
        assert!(mod_rs.contains("#[api(read, write)]\n    pub tag: Embedded<Tag>,"));
        assert!(mod_rs.contains(
            "#[api(read, filter(date), sortable)]\n    pub published_at: DateTime<Utc>,"
        ));
        assert!(
            mod_rs
                .contains("#[api(read, write, filter(range), sortable)]\n    pub price: Decimal,")
        );
        assert!(mod_rs.contains("#[api(read, write, filter(boolean))]\n    pub in_stock: bool,"));
        assert!(
            mod_rs.contains("#[api(read, write, filter(numeric), sortable)]\n    pub pages: i32,")
        );

        let entity_rs = &files
            .iter()
            .find(|f| f.relative_path == Path::new("book/entity/mod.rs"))
            .unwrap()
            .contents;
        assert!(entity_rs.contains("#[sea_orm(primary_key, auto_increment = false)]"));
        assert!(entity_rs.contains("pub id: Uuid,"));
        assert!(entity_rs.contains("pub author_id: Uuid,"));
        assert!(entity_rs.contains("use chrono::{DateTime, Utc};"));
        assert!(entity_rs.contains("use rust_decimal::Decimal;"));
        assert!(entity_rs.contains(
            "#[sea_orm(column_type = \"Decimal(Some((19, 4)))\")]\n    pub price: Decimal,"
        ));

        let mapper_rs = &files
            .iter()
            .find(|f| f.relative_path == Path::new("book/mapper/mod.rs"))
            .unwrap()
            .contents;
        assert!(mapper_rs.contains("use veyrheim::{ApiError, Iri};"));
        assert!(mapper_rs.contains("author: Iri::from_id(model.author_id),"));
        assert!(mapper_rs.contains("BookFilterable::Author => entity::Column::AuthorId,"));
        assert!(mapper_rs.contains("impl OrmResource for Book"));
        assert!(mapper_rs.contains("impl OrmMutableResource for Book"));
        assert!(mapper_rs.contains("id: Set(Uuid::now_v7()),"));
        assert!(mapper_rs.contains("author_id: Set(self.author.into_id()),"));
        assert!(mapper_rs.contains("published_at: Set(Utc::now()),"));
    }

    #[test]
    fn non_interactive_uses_defaults_and_flags() {
        let mut prompter = NonInteractivePrompter;
        let index = ProjectIndex::default();
        let res = resolve_resource_wizard(
            &mut prompter,
            &index,
            Theme::plain(),
            Some("Note".to_owned()),
            None,
            PathBuf::from("src"),
            None,
            None,
            None,
            ResourceCompanions::default(),
            false,
        )
        .unwrap();
        let ResourceResolution::Create {
            opts,
            security,
            companions,
        } = res
        else {
            panic!("expected Create resolution");
        };
        assert_eq!(opts.name, "Note");
        assert_eq!(opts.operations, OperationKind::ALL.to_vec());
        assert!(security.is_none());
        assert_eq!(companions, ResourceCompanions::default());
    }

    #[test]
    fn resource_wizard_creates_and_updates_existing_resources() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_res_wizard_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        let index = ProjectIndex {
            has_orm: true,
            security_attributes: vec!["ROLE_ADMIN".to_owned()],
            ..ProjectIndex::default()
        };

        let resource_name = "Book";
        let operations = "get,post";
        let field_name = "title";
        let field_type = "string";
        let nullable = "n";
        let finish_fields = "";
        let no_security_rule = "";
        let create_companions = "";
        let create_input = format!(
            "{resource_name}\n{operations}\n{field_name}\n{field_type}\n{nullable}\n{finish_fields}\n{no_security_rule}\n{create_companions}\n"
        );
        let create_in = Cursor::new(create_input);
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(create_in, &mut out, true);
        let res = resolve_resource_wizard(
            &mut prompter,
            &index,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            None,
            None,
            ResourceCompanions::default(),
            false,
        )
        .unwrap();

        let rendered_prompts = String::from_utf8(out).unwrap();
        assert!(!rendered_prompts.contains("Primary identifier type"));
        assert!(rendered_prompts.contains("Create migration, seeder, and integration tests?"));

        let ResourceResolution::Create {
            opts,
            security,
            companions,
        } = res
        else {
            panic!("expected Create resolution");
        };
        assert_eq!(opts.name, "Book");
        assert!(security.is_none());
        assert_eq!(companions, ResourceCompanions::default());
        assert_eq!(opts.fields.len(), 1);
        assert_eq!(opts.fields[0].name, "title");

        let plan = plan_new_resource(&opts, security.as_deref(), true).unwrap();
        assert!(!plan.is_empty());
        create_resource(&opts).unwrap();

        let update_field_name = "isbn";
        let update_field_type = "string";
        let update_nullable = "y";
        let update_input = format!(
            "{resource_name}\n{update_field_name}\n{update_field_type}\n{update_nullable}\n{finish_fields}\n"
        );
        let update_in = Cursor::new(update_input);
        let mut out2 = Vec::new();
        let mut prompter2 = IoPrompter::new(update_in, &mut out2, true);
        let res2 = resolve_resource_wizard(
            &mut prompter2,
            &index,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            None,
            None,
            ResourceCompanions::default(),
            false,
        )
        .unwrap();

        let ResourceResolution::Update {
            name, new_fields, ..
        } = res2
        else {
            panic!("expected Update resolution");
        };
        assert_eq!(name, "Book");
        assert_eq!(
            new_fields,
            vec![FieldSpec {
                name: "isbn".to_owned(),
                rust_type: "Option<String>".to_owned(),
            }]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resource_wizard_interactive_companion_opt_out() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_res_opt_out_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        let index = ProjectIndex::default();

        let opt_out_input = "Author\nget\nname\nstring\nn\n\n\nn\n";
        let mut opt_out_buf = Vec::new();
        let mut opt_out_prompter =
            IoPrompter::new(Cursor::new(opt_out_input), &mut opt_out_buf, true);
        let opt_out_res = resolve_resource_wizard(
            &mut opt_out_prompter,
            &index,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            None,
            None,
            ResourceCompanions::default(),
            false,
        )
        .unwrap();
        let ResourceResolution::Create {
            companions: opt_out_companions,
            ..
        } = opt_out_res
        else {
            panic!("expected Create resolution");
        };
        assert_eq!(opt_out_companions, ResourceCompanions::none());

        let _ = fs::remove_dir_all(&dir);
    }
}

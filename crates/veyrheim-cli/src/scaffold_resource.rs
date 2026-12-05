//! Scaffolding generator for `veyrheim make:resource`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::makers::field_wizard::{FieldWizardMode, prompt_fields_wizard};
use crate::makers::plan::FileEditPlan;
use crate::makers::plan_from_generated;
use crate::makers::updater::parse_existing_struct_fields;
use crate::naming::{is_valid_rust_ident, pluralize, to_kebab_case, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::theme::Theme;
use crate::wiring::WireItem;

/// Supported primary identifier types for generated resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdType {
    /// Time-ordered UUID v7 (`uuid::Uuid`).
    #[default]
    Uuid,
    /// Signed 32-bit integer (`i32`).
    I32,
    /// Arbitrary string slug (`String`).
    String,
}

impl IdType {
    /// Parses a CLI identifier type argument (`uuid`, `i32`, or `string`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not one of `uuid`, `i32`, or `string`.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "uuid" => Ok(Self::Uuid),
            "i32" | "int" | "integer" => Ok(Self::I32),
            "string" | "str" => Ok(Self::String),
            other => bail!("unsupported --id-type `{other}`; expected `uuid`, `i32`, or `string`"),
        }
    }

    /// Returns the Rust type name for this identifier kind.
    pub const fn rust_type(self) -> &'static str {
        match self {
            Self::Uuid => "Uuid",
            Self::I32 => "i32",
            Self::String => "String",
        }
    }
}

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

    fn is_option(&self) -> bool {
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
        let inner = self.inner_type();
        inner.starts_with("Embedded<") && inner.ends_with('>')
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
    /// Default primary identifier type.
    pub id_type: IdType,
    /// Default operations.
    pub operations: Vec<OperationKind>,
    /// Whether ORM scaffolding is enabled by default.
    pub orm: bool,
}

impl Default for ResourcePromptDefaults {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("src"),
            id_type: IdType::Uuid,
            operations: OperationKind::ALL.to_vec(),
            orm: false,
        }
    }
}

/// Resolves [`MakeResourceOptions`] and an optional resource-level `security` expression,
/// prompting interactively via `prompter` when `prompter.is_interactive()` is `true` and CLI
/// arguments are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing in non-interactive mode or any value fails
/// validation.
#[allow(clippy::too_many_arguments)]
pub fn resolve_resource_options_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    path: Option<String>,
    dir: PathBuf,
    id_type: Option<String>,
    operations: Option<String>,
    fields: Option<String>,
    orm: Option<bool>,
    security: Option<String>,
    force: bool,
) -> Result<(MakeResourceOptions, Option<String>)> {
    let resolved_name = match name {
        Some(n) => n,
        None => prompter.text("Resource name (PascalCase, e.g. Article)", None)?,
    };

    let resolved_id_type = match id_type {
        Some(raw) => IdType::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx = prompter.select("Primary identifier type", &["uuid", "i32", "string"], 0)?;
            match idx {
                1 => IdType::I32,
                2 => IdType::String,
                _ => IdType::Uuid,
            }
        }
        None => IdType::Uuid,
    };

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
        None if prompter.is_interactive() => {
            let mut collected = Vec::new();
            loop {
                let entry = prompter.text(
                    "Add field (`name:Type`, or leave empty to finish)",
                    Some(""),
                )?;
                let trimmed = entry.trim();
                if trimmed.is_empty() {
                    break;
                }
                let mut parsed = FieldSpec::parse_csv(trimmed)?;
                collected.append(&mut parsed);
            }
            collected
        }
        None => Vec::new(),
    };

    let resolved_orm = match orm {
        Some(v) => v,
        None if prompter.is_interactive() => {
            prompter.confirm("Generate SeaORM entity, mapper, and DB providers?", false)?
        }
        None => false,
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
            let rule = prompter.text(
                "Optional security rule (e.g. `is_granted('ROLE_USER')`, blank for none)",
                Some(""),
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

    Ok((
        MakeResourceOptions {
            name: resolved_name,
            path,
            dir,
            id_type: resolved_id_type,
            operations: resolved_ops,
            fields: resolved_fields,
            orm: resolved_orm,
            force,
        },
        resolved_security,
    ))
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
/// in place. Otherwise guides through ID type, operations, field-by-field wizard, ORM toggle,
/// and security expression with autocomplete from `index`.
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
    id_type: Option<String>,
    operations: Option<String>,
    fields: Option<String>,
    orm: Option<bool>,
    security: Option<String>,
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

    let resolved_id_type = match id_type {
        Some(raw) => IdType::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new("uuid", "Time-ordered UUID v7 (recommended)"),
                SelectItem::new("i32", "Auto-increment 32-bit signed integer"),
                SelectItem::new("string", "Custom string slug identifier"),
            ];
            let idx = prompter.select_items("Primary identifier type", &items, 0)?;
            match idx {
                1 => IdType::I32,
                2 => IdType::String,
                _ => IdType::Uuid,
            }
        }
        None => IdType::Uuid,
    };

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

    let resolved_orm = match orm {
        Some(v) => v,
        None if prompter.is_interactive() => prompter.confirm(
            "Generate SeaORM entity, mapper, and DB providers?",
            index.has_orm,
        )?,
        None => index.has_orm,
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

    Ok(ResourceResolution::Create {
        opts: MakeResourceOptions {
            name: pascal,
            path,
            dir,
            id_type: resolved_id_type,
            operations: resolved_ops,
            fields: resolved_fields,
            orm: resolved_orm,
            force,
        },
        security: resolved_security,
    })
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
    let pascal = to_pascal_case(&opts.name);
    let snake = to_snake_case(&pascal);
    let files = generate_resource_files_with_security(opts, security)?;
    let store_type = if opts.orm {
        None
    } else {
        Some(format!("{snake}::{pascal}Store"))
    };
    let wire_item = WireItem::Resource {
        mod_name: snake,
        struct_name: pascal.clone(),
        store_type,
    };
    let next_steps = if opts.orm {
        vec![
            "Run `veyrheim migrations:diff` to generate a SQL migration for the new entity."
                .to_owned(),
            format!("Run `veyrheim make:test {pascal}` to scaffold HTTP integration tests."),
        ]
    } else {
        vec![format!(
            "Run `veyrheim make:test {pascal}` to scaffold HTTP integration tests."
        )]
    };

    plan_from_generated(
        format!("Create resource `{pascal}`"),
        &opts.dir,
        &files,
        Some((&opts.dir, &wire_item, no_wire)),
        &next_steps,
    )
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
    /// Primary identifier type.
    pub id_type: IdType,
    /// Selected CRUD operations.
    pub operations: Vec<OperationKind>,
    /// Non-ID resource properties.
    pub fields: Vec<FieldSpec>,
    /// Whether to generate ORM `entity/`, `mapper/`, and `veyrheim::orm` provider/processor skeletons.
    pub orm: bool,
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
    let mut files = vec![GeneratedFile {
        relative_path: root.join("mod.rs"),
        contents: render_resource_mod(&pascal, &snake, &base_path, opts, &fields, security),
    }];

    if opts.orm {
        files.push(GeneratedFile {
            relative_path: root.join("entity/mod.rs"),
            contents: render_orm_entity(&pascal, &plural_snake, opts.id_type, &fields),
        });
        files.push(GeneratedFile {
            relative_path: root.join("mapper/mod.rs"),
            contents: render_orm_mapper(&pascal, &snake, &fields),
        });
        append_orm_providers(&mut files, &root, &pascal, &snake, opts);
        append_orm_processors(&mut files, &root, &pascal, &snake, opts, &fields);
    } else {
        files.push(GeneratedFile {
            relative_path: root.join("store.rs"),
            contents: render_in_memory_store(&pascal, &snake, opts.id_type),
        });
        append_in_memory_providers(&mut files, &root, &pascal, opts);
        append_in_memory_processors(&mut files, &root, &pascal, &snake, opts);
    }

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

#[allow(clippy::too_many_lines)]
fn render_resource_mod(
    pascal: &str,
    snake: &str,
    base_path: &str,
    opts: &MakeResourceOptions,
    fields: &[FieldSpec],
    security: Option<&str>,
) -> String {
    let mut s =
        format!("//! `{pascal}` resource slice: API contract, providers, and processors.\n\n");
    s.push_str(if opts.orm {
        "pub mod entity;\npub mod mapper;\n"
    } else {
        "pub mod store;\n"
    });
    if has_create(&opts.operations) || has_update(&opts.operations) || has_delete(&opts.operations)
    {
        s.push_str("pub mod processor;\n");
    }
    if has_item_provider(&opts.operations) || has_collection_provider(&opts.operations) {
        s.push_str("pub mod provider;\n");
    }
    s.push('\n');

    let needs_chrono_dt = fields.iter().any(FieldSpec::needs_chrono_datetime);
    let needs_chrono_date = fields.iter().any(FieldSpec::needs_chrono_naive_date);
    let needs_decimal = fields.iter().any(FieldSpec::needs_decimal);
    let needs_uuid =
        opts.id_type == IdType::Uuid || fields.iter().any(|f| f.inner_type() == "Uuid");
    let needs_iri = fields.iter().any(|f| f.any_iri_target().is_some());
    let needs_embedded = fields.iter().any(FieldSpec::is_embedded);

    match (needs_chrono_dt, needs_chrono_date) {
        (true, true) => s.push_str("use chrono::{DateTime, NaiveDate, Utc};\n"),
        (true, false) => s.push_str("use chrono::{DateTime, Utc};\n"),
        (false, true) => s.push_str("use chrono::NaiveDate;\n"),
        (false, false) => {}
    }
    if needs_decimal {
        s.push_str("use rust_decimal::Decimal;\n");
    }
    if needs_uuid {
        s.push_str("use uuid::Uuid;\n");
    }
    let mut veyrheim_imports = vec!["ApiResource"];
    if needs_embedded {
        veyrheim_imports.push("Embedded");
    }
    if needs_iri {
        veyrheim_imports.push("Iri");
    }
    if veyrheim_imports.len() == 1 {
        s.push_str("use veyrheim::ApiResource;\n\n");
    } else {
        let _ = writeln!(s, "use veyrheim::{{{}}};\n", veyrheim_imports.join(", "));
    }
    append_state_imports(&mut s, pascal, &opts.operations);

    let _ = writeln!(s, "/// Public API contract for `{pascal}`.");
    s.push_str("#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]\n");
    s.push_str("#[garde(allow_unvalidated)]\n#[api(\n");
    let _ = writeln!(s, "    short_name = \"{pascal}\",");
    let _ = writeln!(s, "    path = \"{base_path}\",");
    let _ = writeln!(s, "    description = \"{pascal} API resource.\",");
    if let Some(rule) = security.filter(|r| !r.trim().is_empty()) {
        let escaped = rule.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(s, "    security = \"{escaped}\",");
    }
    s.push_str("    validate,\n    operations(\n");
    for op in &opts.operations {
        let line = match op {
            OperationKind::Get => format!("get(provider = {pascal}ItemProvider)"),
            OperationKind::GetCollection => {
                format!("get_collection(provider = {pascal}CollectionProvider)")
            }
            OperationKind::Post => format!("post(processor = Create{pascal}Processor)"),
            OperationKind::Put => {
                format!("put(provider = {pascal}ItemProvider, processor = Update{pascal}Processor)")
            }
            OperationKind::Patch => format!(
                "patch(provider = {pascal}ItemProvider, processor = Update{pascal}Processor)"
            ),
            OperationKind::Delete => format!(
                "delete(provider = {pascal}ItemProvider, processor = Delete{pascal}Processor)"
            ),
        };
        let _ = writeln!(s, "        {line},");
    }
    s.push_str("    ),\n)]\n");
    let _ = writeln!(s, "pub struct {pascal} {{");
    let _ = writeln!(
        s,
        "    /// Canonical `{snake}` identifier.\n    #[api(read, identifier)]\n    pub id: {},",
        opts.id_type.rust_type()
    );
    for field in fields {
        s.push('\n');
        s.push_str(&render_resource_field(field));
    }
    s.push_str("}\n");
    s
}

/// Renders a single annotated `ApiResource` struct field block (including leading doc comment
/// and `#[api(...)]` / `#[garde(...)]` attributes).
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

fn append_state_imports(s: &mut String, pascal: &str, ops: &[OperationKind]) {
    let mut processor_imports = Vec::new();
    if has_create(ops) {
        processor_imports.push(format!("Create{pascal}Processor"));
    }
    if has_update(ops) {
        processor_imports.push(format!("Update{pascal}Processor"));
    }
    if has_delete(ops) {
        processor_imports.push(format!("Delete{pascal}Processor"));
    }
    if !processor_imports.is_empty() {
        let _ = writeln!(
            s,
            "use self::processor::{{{}}};",
            processor_imports.join(", ")
        );
    }

    let mut provider_imports = Vec::new();
    if has_collection_provider(ops) {
        provider_imports.push(format!("{pascal}CollectionProvider"));
    }
    if has_item_provider(ops) {
        provider_imports.push(format!("{pascal}ItemProvider"));
    }
    if !provider_imports.is_empty() {
        let _ = writeln!(
            s,
            "use self::provider::{{{}}};",
            provider_imports.join(", ")
        );
    }
    s.push('\n');
}

fn render_in_memory_store(pascal: &str, snake: &str, id_type: IdType) -> String {
    let id_ty = id_type.rust_type();
    let atomic_import = if id_type == IdType::I32 {
        "use std::sync::atomic::{AtomicI32, Ordering};\n"
    } else {
        ""
    };
    let uuid_import = if id_type == IdType::Uuid {
        "use uuid::Uuid;\n"
    } else {
        ""
    };
    let next_id_field = if id_type == IdType::I32 {
        "    next_id: Arc<AtomicI32>,\n"
    } else {
        ""
    };
    let next_id_body = match id_type {
        IdType::Uuid => "Uuid::now_v7()",
        IdType::I32 => "self.next_id.fetch_add(1, Ordering::Relaxed) + 1",
        IdType::String => r#"format!("item-{}", self.len() + 1)"#,
    };

    format!(
        r#"//! In-memory state store for [`crate::{snake}::{pascal}`].

use std::collections::BTreeMap;
{atomic_import}use std::sync::{{Arc, RwLock}};
{uuid_import}
use super::{pascal};

/// Thread-safe in-memory store registered via `App::state({pascal}Store::default())`.
#[derive(Clone, Default, Debug)]
pub struct {pascal}Store {{
    items: Arc<RwLock<BTreeMap<{id_ty}, {pascal}>>>,
{next_id_field}}}

impl {pascal}Store {{
    /// Allocates a fresh identifier for newly created items.
    pub fn next_id(&self) -> {id_ty} {{
        {next_id_body}
    }}

    /// Looks up a [`{pascal}`] by identifier.
    pub fn get(&self, id: &{id_ty}) -> Option<{pascal}> {{
        self.items.read().expect("store lock").get(id).cloned()
    }}

    /// Returns all stored [`{pascal}`] items in identifier order.
    pub fn all(&self) -> Vec<{pascal}> {{
        self.items.read().expect("store lock").values().cloned().collect()
    }}

    /// Returns the number of stored items.
    pub fn len(&self) -> usize {{
        self.items.read().expect("store lock").len()
    }}

    /// Returns `true` when the store is empty.
    pub fn is_empty(&self) -> bool {{
        self.len() == 0
    }}

    /// Inserts or updates an item.
    pub fn upsert(&self, item: {pascal}) -> {pascal} {{
        self.items.write().expect("store lock").insert(item.id.clone(), item.clone());
        item
    }}

    /// Removes an item by identifier.
    pub fn remove(&self, id: &{id_ty}) {{
        self.items.write().expect("store lock").remove(id);
    }}
}}
"#
    )
}

fn render_provider_mod(pascal: &str, want_item: bool, want_coll: bool, label: &str) -> String {
    let mut s = format!("//! {label} state providers for [`super::{pascal}`].\n\n");
    if want_coll {
        s.push_str("pub mod collection;\n");
    }
    if want_item {
        s.push_str("pub mod item;\n");
    }
    s.push('\n');
    if want_coll {
        let _ = writeln!(s, "pub use collection::{pascal}CollectionProvider;");
    }
    if want_item {
        let _ = writeln!(s, "pub use item::{pascal}ItemProvider;");
    }
    s
}

fn render_processor_mod(
    pascal: &str,
    want_create: bool,
    want_update: bool,
    want_delete: bool,
    label: &str,
) -> String {
    let mut s = format!("//! {label} state processors for [`super::{pascal}`].\n\n");
    if want_create {
        s.push_str("pub mod create;\n");
    }
    if want_delete {
        s.push_str("pub mod delete;\n");
    }
    if want_update {
        s.push_str("pub mod update;\n");
    }
    s.push('\n');
    if want_create {
        let _ = writeln!(s, "pub use create::Create{pascal}Processor;");
    }
    if want_delete {
        let _ = writeln!(s, "pub use delete::Delete{pascal}Processor;");
    }
    if want_update {
        let _ = writeln!(s, "pub use update::Update{pascal}Processor;");
    }
    s
}

fn append_in_memory_providers(
    files: &mut Vec<GeneratedFile>,
    root: &Path,
    pascal: &str,
    opts: &MakeResourceOptions,
) {
    let want_item = has_item_provider(&opts.operations);
    let want_coll = has_collection_provider(&opts.operations);
    if !want_item && !want_coll {
        return;
    }

    files.push(GeneratedFile {
        relative_path: root.join("provider/mod.rs"),
        contents: render_provider_mod(pascal, want_item, want_coll, "In-memory"),
    });

    if want_item {
        files.push(GeneratedFile {
            relative_path: root.join("provider/item.rs"),
            contents: format!(
                r"//! Item state provider for [`{pascal}`].

use veyrheim::{{ApiError, ItemContext, ItemProvider, provider}};

use super::super::store::{pascal}Store;
use super::super::{pascal};

/// Loads a single [`{pascal}`] by identifier from [`{pascal}Store`].
#[provider(store: {pascal}Store)]
impl ItemProvider<{pascal}> for {pascal}ItemProvider {{
    async fn provide(&self, ctx: &ItemContext<{pascal}>) -> Result<Option<{pascal}>, ApiError> {{
        Ok(self.store.get(ctx.id()))
    }}
}}
"
            ),
        });
    }

    if want_coll {
        files.push(GeneratedFile {
            relative_path: root.join("provider/collection.rs"),
            contents: format!(
                r"//! Collection state provider for [`{pascal}`].

use veyrheim::{{ApiError, CollectionContext, CollectionProvider, Page, provider}};

use super::super::store::{pascal}Store;
use super::super::{pascal};

/// Loads a paginated collection of [`{pascal}`] items from [`{pascal}Store`].
#[provider(store: {pascal}Store)]
impl CollectionProvider<{pascal}> for {pascal}CollectionProvider {{
    async fn provide(
        &self,
        ctx: &CollectionContext<{pascal}>,
    ) -> Result<Page<{pascal}>, ApiError> {{
        let all = self.store.all();
        let total = all.len() as u64;
        let offset = usize::try_from(ctx.pagination().offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(ctx.pagination().items_per_page()).unwrap_or(0);
        let items: Vec<{pascal}> = all.into_iter().skip(offset).take(limit).collect();
        Ok(Page::numbered(
            items,
            ctx.pagination().page(),
            ctx.pagination().items_per_page(),
            total,
        ))
    }}
}}
"
            ),
        });
    }
}

fn append_in_memory_processors(
    files: &mut Vec<GeneratedFile>,
    root: &Path,
    pascal: &str,
    snake: &str,
    opts: &MakeResourceOptions,
) {
    let want_create = has_create(&opts.operations);
    let want_update = has_update(&opts.operations);
    let want_delete = has_delete(&opts.operations);
    if !want_create && !want_update && !want_delete {
        return;
    }

    files.push(GeneratedFile {
        relative_path: root.join("processor/mod.rs"),
        contents: render_processor_mod(pascal, want_create, want_update, want_delete, "In-memory"),
    });

    if want_create {
        files.push(GeneratedFile {
            relative_path: root.join("processor/create.rs"),
            contents: format!(
                r"//! Create processor for [`{pascal}`].

use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::store::{pascal}Store;
use super::super::{pascal};

/// Creates a new [`{pascal}`] in [`{pascal}Store`].
#[processor(store: {pascal}Store)]
impl Processor<{pascal}> for Create{pascal}Processor {{
    async fn process(
        &self,
        mut {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        {snake}.id = self.store.next_id();
        Ok(Some(self.store.upsert({snake})))
    }}
}}
"
            ),
        });
    }

    if want_update {
        files.push(GeneratedFile {
            relative_path: root.join("processor/update.rs"),
            contents: format!(
                r"//! Update processor for [`{pascal}`].

use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::store::{pascal}Store;
use super::super::{pascal};

/// Persists `PUT` and `PATCH` updates for [`{pascal}`].
#[processor(store: {pascal}Store)]
impl Processor<{pascal}> for Update{pascal}Processor {{
    async fn process(
        &self,
        {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        Ok(Some(self.store.upsert({snake})))
    }}
}}
"
            ),
        });
    }

    if want_delete {
        files.push(GeneratedFile {
            relative_path: root.join("processor/delete.rs"),
            contents: format!(
                r"//! Delete processor for [`{pascal}`].

use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::store::{pascal}Store;
use super::super::{pascal};

/// Removes an existing [`{pascal}`] from [`{pascal}Store`].
#[processor(store: {pascal}Store)]
impl Processor<{pascal}> for Delete{pascal}Processor {{
    async fn process(
        &self,
        {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        self.store.remove(&{snake}.id);
        Ok(None)
    }}
}}
"
            ),
        });
    }
}

fn render_orm_entity(
    pascal: &str,
    table_name: &str,
    id_type: IdType,
    fields: &[FieldSpec],
) -> String {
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
    if id_type == IdType::I32 {
        s.push_str("    /// Auto-increment primary key.\n    #[sea_orm(primary_key)]\n");
    } else {
        s.push_str(
            "    /// Application-assigned primary key.\n    #[sea_orm(primary_key, auto_increment = false)]\n",
        );
    }
    let _ = writeln!(s, "    pub id: {},", id_type.rust_type());
    for field in fields {
        let col_name = field.orm_column_name();
        let col_type = field.orm_column_type();
        let _ = writeln!(s, "    /// `{col_name}` column.");
        let _ = writeln!(s, "    pub {col_name}: {col_type},");
    }
    s.push_str("}\n\n");
    let _ = writeln!(s, "/// Relations for `{table_name}`.");
    s.push_str("#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]\n");
    s.push_str("pub enum Relation {}\n\nimpl ActiveModelBehavior for ActiveModel {}\n");
    s
}

fn render_orm_mapper(pascal: &str, snake: &str, fields: &[FieldSpec]) -> String {
    let has_iri = fields.iter().any(|f| f.any_iri_target().is_some());
    let iri_import = if has_iri {
        "use veyrheim::Iri;\n\n"
    } else {
        ""
    };
    let mut s = format!(
        r"//! Explicit mapping between ORM models/columns and [`{pascal}`].

{iri_import}use super::{{{pascal}, {pascal}Filterable, entity}};

/// Maps an ORM [`entity::Model`] into a [`{pascal}`] API resource.
pub fn to_{snake}(model: entity::Model) -> {pascal} {{
    {pascal} {{
        id: model.id,
"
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
        r"    }}
}}

/// Exhaustive compile-time mapping from [`{pascal}Filterable`] to ORM columns.
pub const fn {snake}_column(prop: {pascal}Filterable) -> entity::Column {{
    match prop {{"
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
    s.push_str("    }\n}\n");
    s
}

fn append_orm_providers(
    files: &mut Vec<GeneratedFile>,
    root: &Path,
    pascal: &str,
    snake: &str,
    opts: &MakeResourceOptions,
) {
    let want_item = has_item_provider(&opts.operations);
    let want_coll = has_collection_provider(&opts.operations);
    if !want_item && !want_coll {
        return;
    }

    files.push(GeneratedFile {
        relative_path: root.join("provider/mod.rs"),
        contents: render_provider_mod(pascal, want_item, want_coll, "ORM"),
    });

    if want_item {
        let id_arg = if opts.id_type == IdType::String {
            "ctx.id().clone()"
        } else {
            "*ctx.id()"
        };
        files.push(GeneratedFile {
            relative_path: root.join("provider/item.rs"),
            contents: format!(
                r"//! Item state provider for [`{pascal}`].

use sea_orm::{{DatabaseConnection, EntityTrait}};
use veyrheim::orm::OrmResultExt;
use veyrheim::{{ApiError, ItemContext, ItemProvider, provider}};

use super::super::mapper::to_{snake};
use super::super::{{{pascal}, entity}};

/// Loads a single [`{pascal}`] row by primary key.
#[provider(db: DatabaseConnection)]
impl ItemProvider<{pascal}> for {pascal}ItemProvider {{
    async fn provide(&self, ctx: &ItemContext<{pascal}>) -> Result<Option<{pascal}>, ApiError> {{
        let row = entity::Entity::find_by_id({id_arg})
            .one(&self.db)
            .await
            .into_api_error()?;
        Ok(row.map(to_{snake}))
    }}
}}
"
            ),
        });
    }

    if want_coll {
        files.push(GeneratedFile {
            relative_path: root.join("provider/collection.rs"),
            contents: format!(
                r"//! Collection state provider for [`{pascal}`].

use sea_orm::{{DatabaseConnection, EntityTrait}};
use veyrheim::orm::{{OrmQueryExt, paginate}};
use veyrheim::{{ApiError, CollectionContext, CollectionProvider, Page, provider}};

use super::super::mapper::{{{snake}_column, to_{snake}}};
use super::super::{{{pascal}, entity}};

/// Loads a filtered, sorted, paginated collection of [`{pascal}`] rows.
#[provider(db: DatabaseConnection)]
impl CollectionProvider<{pascal}> for {pascal}CollectionProvider {{
    async fn provide(
        &self,
        ctx: &CollectionContext<{pascal}>,
    ) -> Result<Page<{pascal}>, ApiError> {{
        let query = entity::Entity::find()
            .apply_filters(ctx.filters(), {snake}_column)
            .apply_order(ctx.order(), {snake}_column);
        paginate(query, ctx.pagination(), &self.db, to_{snake}).await
    }}
}}
"
            ),
        });
    }
}

fn append_orm_processors(
    files: &mut Vec<GeneratedFile>,
    root: &Path,
    pascal: &str,
    snake: &str,
    opts: &MakeResourceOptions,
    fields: &[FieldSpec],
) {
    let want_create = has_create(&opts.operations);
    let want_update = has_update(&opts.operations);
    let want_delete = has_delete(&opts.operations);
    if !want_create && !want_update && !want_delete {
        return;
    }

    files.push(GeneratedFile {
        relative_path: root.join("processor/mod.rs"),
        contents: render_processor_mod(pascal, want_create, want_update, want_delete, "ORM"),
    });

    let mut set_fields = String::new();
    for field in fields {
        if field.iri_target().is_some() {
            let col = field.orm_column_name();
            let _ = writeln!(
                set_fields,
                "            {col}: Set({snake}.{name}.extract()?),",
                name = field.name
            );
        } else if field.is_option_iri() {
            let col = field.orm_column_name();
            let _ = writeln!(
                set_fields,
                "            {col}: Set({snake}.{name}.map(|v| v.extract()).transpose()?),",
                name = field.name
            );
        } else {
            let _ = writeln!(
                set_fields,
                "            {name}: Set({snake}.{name}),",
                name = field.name
            );
        }
    }

    if want_create {
        files.push(GeneratedFile {
            relative_path: root.join("processor/create.rs"),
            contents: render_orm_create_processor(pascal, snake, opts.id_type, &set_fields),
        });
    }

    if want_update {
        files.push(GeneratedFile {
            relative_path: root.join("processor/update.rs"),
            contents: format!(
                r"//! Update processor for [`{pascal}`].

use sea_orm::ActiveValue::Set;
use sea_orm::{{ActiveModelTrait, DatabaseConnection}};
use veyrheim::orm::OrmResultExt;
use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::mapper::to_{snake};
use super::super::{{{pascal}, entity}};

/// Updates an existing [`{pascal}`] row.
#[processor(db: DatabaseConnection)]
impl Processor<{pascal}> for Update{pascal}Processor {{
    async fn process(
        &self,
        {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        let saved = entity::ActiveModel {{
            id: Set({snake}.id),
{set_fields}        }}
        .update(&self.db)
        .await
        .into_api_error()?;
        Ok(Some(to_{snake}(saved)))
    }}
}}
"
            ),
        });
    }

    if want_delete {
        files.push(GeneratedFile {
            relative_path: root.join("processor/delete.rs"),
            contents: format!(
                r"//! Delete processor for [`{pascal}`].

use sea_orm::{{DatabaseConnection, EntityTrait}};
use veyrheim::orm::OrmResultExt;
use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::{{{pascal}, entity}};

/// Deletes an existing [`{pascal}`] row.
#[processor(db: DatabaseConnection)]
impl Processor<{pascal}> for Delete{pascal}Processor {{
    async fn process(
        &self,
        {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        entity::Entity::delete_by_id({snake}.id)
            .exec(&self.db)
            .await
            .into_api_error()?;
        Ok(None)
    }}
}}
"
            ),
        });
    }
}

fn render_orm_create_processor(
    pascal: &str,
    snake: &str,
    id_type: IdType,
    set_fields: &str,
) -> String {
    let id_line = match id_type {
        IdType::Uuid => "            id: Set(Uuid::now_v7()),\n",
        IdType::I32 => "            id: NotSet,\n",
        IdType::String => "            id: Set(uuid::Uuid::now_v7().to_string()),\n",
    };
    let active_val_import = if id_type == IdType::I32 {
        "use sea_orm::ActiveValue::{NotSet, Set};\n"
    } else {
        "use sea_orm::ActiveValue::Set;\n"
    };
    let uuid_import = if id_type == IdType::Uuid {
        "use uuid::Uuid;\n"
    } else {
        ""
    };
    format!(
        r"//! Create processor for [`{pascal}`].

{active_val_import}use sea_orm::{{ActiveModelTrait, DatabaseConnection}};
{uuid_import}use veyrheim::orm::OrmResultExt;
use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use super::super::mapper::to_{snake};
use super::super::{{{pascal}, entity}};

/// Inserts a new [`{pascal}`] row into the database.
#[processor(db: DatabaseConnection)]
impl Processor<{pascal}> for Create{pascal}Processor {{
    async fn process(
        &self,
        {snake}: {pascal},
        _ctx: &ProcessContext<{pascal}>,
    ) -> Result<Option<{pascal}>, ApiError> {{
        let saved = entity::ActiveModel {{
{id_line}{set_fields}        }}
        .insert(&self.db)
        .await
        .into_api_error()?;
        Ok(Some(to_{snake}(saved)))
    }}
}}
"
    )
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
            id_type: IdType::Uuid,
            operations: OperationKind::ALL.to_vec(),
            fields,
            orm: true,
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
        assert!(mod_rs.contains("use veyrheim::{ApiResource, Embedded, Iri};"));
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
        assert!(entity_rs.contains("pub author_id: Uuid,"));
        assert!(entity_rs.contains("use chrono::{DateTime, Utc};"));
        assert!(entity_rs.contains("use rust_decimal::Decimal;"));

        let mapper_rs = &files
            .iter()
            .find(|f| f.relative_path == Path::new("book/mapper/mod.rs"))
            .unwrap()
            .contents;
        assert!(mapper_rs.contains("use veyrheim::Iri;"));
        assert!(mapper_rs.contains("author: Iri::from_id(model.author_id),"));
        assert!(mapper_rs.contains("BookFilterable::Author => entity::Column::AuthorId,"));

        let create_rs = &files
            .iter()
            .find(|f| f.relative_path == Path::new("book/processor/create.rs"))
            .unwrap()
            .contents;
        assert!(create_rs.contains("author_id: Set(book.author.extract()?),"));
    }

    #[test]
    fn interactive_prompter_resolves_resource_options() {
        let input = Cursor::new(
            "Article\n1\nget,post\ntitle:String\nprice:Decimal\n\ny\nis_granted('ROLE_EDITOR')\n",
        );
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        let (opts, security) = resolve_resource_options_interactive(
            &mut prompter,
            None,
            None,
            PathBuf::from("src"),
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();

        assert_eq!(opts.name, "Article");
        assert_eq!(opts.id_type, IdType::Uuid);
        assert_eq!(
            opts.operations,
            vec![OperationKind::Get, OperationKind::Post]
        );
        assert_eq!(opts.fields.len(), 2);
        assert_eq!(opts.fields[0].name, "title");
        assert_eq!(opts.fields[1].rust_type, "Decimal");
        assert!(opts.orm);
        assert_eq!(security.as_deref(), Some("is_granted('ROLE_EDITOR')"));
    }

    #[test]
    fn non_interactive_uses_defaults_and_flags() {
        let mut prompter = NonInteractivePrompter;
        let (opts, security) = resolve_resource_options_interactive(
            &mut prompter,
            Some("Note".to_owned()),
            None,
            PathBuf::from("src"),
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        assert_eq!(opts.name, "Note");
        assert_eq!(opts.id_type, IdType::Uuid);
        assert_eq!(opts.operations, OperationKind::ALL.to_vec());
        assert!(!opts.orm);
        assert!(security.is_none());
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

        // 1. Create mode:
        // name: Book, id: 1 (uuid), ops: get,post, field: title -> string -> n, blank to stop,
        // orm: default (enter -> true because index.has_orm), security: blank
        let create_in = Cursor::new("Book\n1\nget,post\ntitle\nstring\nn\n\n\n\n");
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
            None,
            None,
            false,
        )
        .unwrap();

        let ResourceResolution::Create { opts, security } = res else {
            panic!("expected Create resolution");
        };
        assert_eq!(opts.name, "Book");
        assert!(opts.orm);
        assert!(security.is_none());
        assert_eq!(opts.fields.len(), 1);
        assert_eq!(opts.fields[0].name, "title");

        let plan = plan_new_resource(&opts, security.as_deref(), true).unwrap();
        assert!(!plan.is_empty());
        create_resource(&opts).unwrap();

        // 2. Update mode (since src/book/mod.rs now exists and force = false):
        // name: Book, field: isbn -> string -> y, blank to stop
        let update_in = Cursor::new("Book\nisbn\nstring\ny\n\n");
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
            None,
            None,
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
}

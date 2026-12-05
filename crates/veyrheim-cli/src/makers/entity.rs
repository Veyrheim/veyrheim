//! Generator for `veyrheim make:entity`.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::makers::field_wizard::{FieldWizardMode, prompt_fields_wizard};
use crate::makers::plan::FileEditPlan;
use crate::makers::updater::parse_existing_struct_fields;
use crate::makers::{MakerOutput, format_maker_summary, plan_from_generated};
use crate::naming::{is_valid_rust_ident, pluralize, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile, IdType, write_generated_files};
use crate::theme::Theme;

/// Options for `veyrheim make:entity`.
#[derive(Debug, Clone)]
pub struct MakeEntityOptions {
    /// Resource / entity name in `PascalCase` (e.g. `Article`).
    pub name: String,
    /// Optional explicit SQL table name (defaults to plural `snake_case`).
    pub table_name: Option<String>,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Primary key type.
    pub id_type: IdType,
    /// Columns to include in the `SeaORM` model.
    pub fields: Vec<FieldSpec>,
    /// Optional `belongs_to` target entity names (e.g. `["Author"]`).
    pub belongs_to: Vec<String>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeEntityOptions`] interactively when flags are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_entity_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    table_name: Option<String>,
    dir: PathBuf,
    id_type: Option<String>,
    fields: Option<String>,
    belongs_to: Vec<String>,
    force: bool,
) -> Result<MakeEntityOptions> {
    let resolved_name = match name {
        Some(n) => n,
        None => prompter.text("Entity name (PascalCase, e.g. Article)", None)?,
    };
    let resolved_id_type = match id_type {
        Some(raw) => IdType::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx = prompter.select("Primary key type", &["uuid", "i32", "string"], 0)?;
            match idx {
                1 => IdType::I32,
                2 => IdType::String,
                _ => IdType::Uuid,
            }
        }
        None => IdType::Uuid,
    };
    let resolved_fields = match fields {
        Some(csv) => FieldSpec::parse_csv(&csv)?,
        None if prompter.is_interactive() => {
            let mut collected = Vec::new();
            loop {
                let entry = prompter.text("Add column (`name:Type`, blank to finish)", Some(""))?;
                let trimmed = entry.trim();
                if trimmed.is_empty() {
                    break;
                }
                collected.append(&mut FieldSpec::parse_csv(trimmed)?);
            }
            collected
        }
        None => Vec::new(),
    };

    Ok(MakeEntityOptions {
        name: resolved_name,
        table_name,
        dir,
        id_type: resolved_id_type,
        fields: resolved_fields,
        belongs_to,
        force,
    })
}

/// Outcome of [`resolve_entity_wizard`]: either scaffold a new `SeaORM` entity or add columns
/// and relations to an existing entity in place.
#[derive(Debug, Clone)]
pub enum EntityResolution {
    /// Scaffold a brand-new `SeaORM` entity file.
    Create(MakeEntityOptions),
    /// Append new columns and/or `belongs_to` relations to an existing entity.
    Update {
        /// Existing entity name in `PascalCase`.
        name: String,
        /// Parent source directory containing `<snake>/entity/mod.rs`.
        dir: PathBuf,
        /// Newly requested columns.
        new_fields: Vec<FieldSpec>,
        /// Newly requested `belongs_to` target entity names.
        new_belongs_to: Vec<String>,
    },
}

/// Project-aware interactive wizard for `veyrheim make:entity`.
///
/// Detects existing `<dir>/<snake>/entity/mod.rs` when `!force` and enters Update mode.
/// Otherwise guides through primary key type, field-by-field column wizard, and `belongs_to`
/// relation selection from discovered entities in `index`.
///
/// # Errors
///
/// Returns an error if required values are missing, validation fails, or an existing entity
/// file cannot be read.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn resolve_entity_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    theme: Theme,
    name: Option<String>,
    table_name: Option<String>,
    dir: PathBuf,
    id_type: Option<String>,
    fields: Option<String>,
    belongs_to: Vec<String>,
    force: bool,
) -> Result<EntityResolution> {
    let mut name_suggestions = index.entity_names();
    for res in index.resource_names() {
        if !name_suggestions.contains(&res) {
            name_suggestions.push(res);
        }
    }

    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid entity identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Entity name (PascalCase, e.g. Article)")
                .placeholder("Article")
                .suggestions(&name_suggestions)
                .validator(&validator),
        )?
    };

    let pascal = to_pascal_case(&resolved_name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{resolved_name}`");
    }
    let snake = to_snake_case(&pascal);
    let existing_entity = dir.join(&snake).join("entity/mod.rs");

    if !force && existing_entity.exists() {
        prompter.print_note(&format!(
            "Entity `{pascal}` already exists! Let's add new columns."
        ));
        let source = fs::read_to_string(&existing_entity)
            .with_context(|| format!("failed to read `{}`", existing_entity.display()))?;
        let existing_cols = parse_existing_struct_fields(&source, "DeriveEntityModel")
            .unwrap_or_else(|_| vec!["id".to_owned()]);
        let new_fields = match fields {
            Some(csv) => FieldSpec::parse_csv(&csv)?,
            None => prompt_fields_wizard(
                prompter,
                index,
                &existing_cols,
                FieldWizardMode::Entity,
                theme,
            )?,
        };
        let new_belongs_to = if belongs_to.is_empty() && prompter.is_interactive() {
            prompt_belongs_to(prompter, index, &pascal)?
        } else {
            belongs_to
        };
        return Ok(EntityResolution::Update {
            name: pascal,
            dir,
            new_fields,
            new_belongs_to,
        });
    }

    let resolved_id_type = match id_type {
        Some(raw) => IdType::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new("uuid", "Time-ordered UUID v7 (recommended)"),
                SelectItem::new("i32", "Auto-increment 32-bit signed integer"),
                SelectItem::new("string", "Custom string primary key"),
            ];
            let idx = prompter.select_items("Primary key type", &items, 0)?;
            match idx {
                1 => IdType::I32,
                2 => IdType::String,
                _ => IdType::Uuid,
            }
        }
        None => IdType::Uuid,
    };

    let resolved_fields = match fields {
        Some(csv) => FieldSpec::parse_csv(&csv)?,
        None => prompt_fields_wizard(
            prompter,
            index,
            &["id".to_owned()],
            FieldWizardMode::Entity,
            theme,
        )?,
    };

    let resolved_belongs_to = if belongs_to.is_empty() && prompter.is_interactive() {
        prompt_belongs_to(prompter, index, &pascal)?
    } else {
        belongs_to
    };

    Ok(EntityResolution::Create(MakeEntityOptions {
        name: pascal,
        table_name,
        dir,
        id_type: resolved_id_type,
        fields: resolved_fields,
        belongs_to: resolved_belongs_to,
        force,
    }))
}

fn prompt_belongs_to(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    self_pascal: &str,
) -> Result<Vec<String>> {
    let candidates: Vec<String> = index
        .entity_names()
        .into_iter()
        .filter(|name| !name.eq_ignore_ascii_case(self_pascal))
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    let picked = prompter.multi_select(
        "Optional belongs_to relations (leave blank for none)",
        &refs,
        &[],
    )?;
    Ok(picked
        .into_iter()
        .filter_map(|idx| candidates.get(idx).cloned())
        .collect())
}

/// Builds a [`FileEditPlan`] for scaffolding a new `SeaORM` entity.
///
/// # Errors
///
/// Returns an error if the entity name is invalid.
pub fn plan_new_entity(opts: &MakeEntityOptions) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(&opts.name);
    let snake = to_snake_case(&pascal);
    let files = generate_entity_files(opts)?;
    plan_from_generated(
        format!("Create entity `{pascal}`"),
        &opts.dir,
        &files,
        None,
        &[
            format!("Declare `pub mod entity;` inside `src/{snake}/mod.rs`."),
            "Run `veyrheim migrations:diff` to generate a SQL migration.".to_owned(),
        ],
    )
}

/// Renders the `SeaORM` `DeriveEntityModel` file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_entity_files(opts: &MakeEntityOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let table_name = opts.table_name.clone().unwrap_or_else(|| pluralize(&snake));

    let fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "name".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let mut s = format!("//! SeaORM entity for the `{table_name}` table.\n\n");
    if fields.iter().any(FieldSpec::is_datetime) {
        s.push_str("use chrono::{DateTime, Utc};\n");
    }
    if fields.iter().any(FieldSpec::is_decimal) {
        s.push_str("use rust_decimal::Decimal;\n");
    }
    s.push_str("use sea_orm::entity::prelude::*;\n\n");
    let _ = writeln!(s, "/// Database row model for `{pascal}`.");
    s.push_str("#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]\n");
    let _ = writeln!(s, "#[sea_orm(table_name = \"{table_name}\")]");
    s.push_str("pub struct Model {\n");
    if opts.id_type == IdType::I32 {
        s.push_str("    /// Auto-increment primary key.\n    #[sea_orm(primary_key)]\n");
    } else {
        s.push_str(
            "    /// Application-assigned primary key.\n    #[sea_orm(primary_key, auto_increment = false)]\n",
        );
    }
    let _ = writeln!(s, "    pub id: {},", opts.id_type.rust_type());
    for field in &fields {
        let col_name = field.orm_column_name();
        let col_type = field.orm_column_type();
        let _ = writeln!(s, "    /// `{col_name}` column.");
        let _ = writeln!(s, "    pub {col_name}: {col_type},");
    }
    s.push_str("}\n\n");

    let _ = writeln!(s, "/// Relations for `{table_name}`.");
    s.push_str("#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]\n");
    if opts.belongs_to.is_empty() {
        s.push_str("pub enum Relation {}\n");
    } else {
        s.push_str("pub enum Relation {\n");
        for target in &opts.belongs_to {
            let target_pascal = to_pascal_case(target);
            let target_snake = to_snake_case(&target_pascal);
            let _ = writeln!(s, "    /// Belongs-to relation to `{target_pascal}`.");
            let _ = writeln!(
                s,
                "    #[sea_orm(belongs_to = \"crate::{target_snake}::entity::Entity\", from = \"Column::{target_pascal}Id\", to = \"crate::{target_snake}::entity::Column::Id\")]"
            );
            let _ = writeln!(s, "    {target_pascal},");
        }
        s.push_str("}\n");
    }
    s.push_str("\nimpl ActiveModelBehavior for ActiveModel {}\n");

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}/entity/mod.rs")),
        contents: s,
    }])
}

/// Writes the generated entity file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_entity(opts: &MakeEntityOptions) -> Result<MakerOutput> {
    let files = generate_entity_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let snake = to_snake_case(&to_pascal_case(&opts.name));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Declare `pub mod entity;` inside `src/{snake}/mod.rs`."
        )],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_entity_with_belongs_to_and_rich_fields() {
        let opts = MakeEntityOptions {
            name: "Book".to_owned(),
            table_name: Some("books".to_owned()),
            dir: PathBuf::from("src"),
            id_type: IdType::Uuid,
            fields: FieldSpec::parse_csv("title:String,author:Iri<Author>,price:Decimal").unwrap(),
            belongs_to: vec!["Author".to_owned()],
            force: false,
        };
        let files = generate_entity_files(&opts).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].relative_path, Path::new("book/entity/mod.rs"));
        assert!(
            files[0]
                .contents
                .contains("#[sea_orm(table_name = \"books\")]")
        );
        assert!(files[0].contents.contains("pub author_id: Uuid,"));
        assert!(files[0].contents.contains("pub price: Decimal,"));
        assert!(
            files[0]
                .contents
                .contains("belongs_to = \"crate::author::entity::Entity\"")
        );
    }

    #[test]
    fn entity_wizard_supports_create_and_update_modes() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_entity_wizard_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();

        let index = ProjectIndex {
            entities: vec![crate::project_index::IndexedEntity {
                name: "Author".to_owned(),
                table_name: "authors".to_owned(),
                file_path: dir.join("author/entity/mod.rs"),
                columns: Vec::new(),
                relations: Vec::new(),
            }],
            ..ProjectIndex::default()
        };

        // 1. Create mode: name Book, pk 1 (uuid), field title -> string -> n, blank to stop, belongs_to: 1 (Author)
        let mut out = Vec::new();
        let mut prompter = crate::prompt::IoPrompter::new(
            std::io::Cursor::new("Book\n1\ntitle\nstring\nn\n\n1\n"),
            &mut out,
            true,
        );
        let res = resolve_entity_wizard(
            &mut prompter,
            &index,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            None,
            Vec::new(),
            false,
        )
        .unwrap();

        let EntityResolution::Create(opts) = res else {
            panic!("expected Create resolution");
        };
        assert_eq!(opts.name, "Book");
        assert_eq!(opts.belongs_to, vec!["Author"]);
        assert_eq!(opts.fields.len(), 1);
        let plan = plan_new_entity(&opts).unwrap();
        assert_eq!(plan.edits.len(), 1);
        create_entity(&opts).unwrap();

        // 2. Update mode (src/book/entity/mod.rs exists and force = false):
        // name Book, field isbn -> string -> n, blank to stop, belongs_to: none
        let mut out2 = Vec::new();
        let mut prompter2 = crate::prompt::IoPrompter::new(
            std::io::Cursor::new("Book\nisbn\nstring\nn\n\nnone\n"),
            &mut out2,
            true,
        );
        let res2 = resolve_entity_wizard(
            &mut prompter2,
            &index,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            None,
            Vec::new(),
            false,
        )
        .unwrap();

        let EntityResolution::Update {
            name,
            new_fields,
            new_belongs_to,
            ..
        } = res2
        else {
            panic!("expected Update resolution");
        };
        assert_eq!(name, "Book");
        assert_eq!(new_fields.len(), 1);
        assert_eq!(new_fields[0].name, "isbn");
        assert_eq!(new_belongs_to, Vec::<String>::new());

        let _ = fs::remove_dir_all(&dir);
    }
}

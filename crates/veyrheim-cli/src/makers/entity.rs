//! Generator for `veyrheim make:entity`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, pluralize, to_pascal_case, to_snake_case};
use crate::prompt::Prompter;
use crate::scaffold_resource::{FieldSpec, GeneratedFile, IdType, write_generated_files};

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
}

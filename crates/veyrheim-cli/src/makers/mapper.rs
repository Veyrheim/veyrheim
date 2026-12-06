//! Generator for `veyrheim make:mapper`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::field_wizard::{FieldWizardMode, prompt_fields_wizard};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile};
use crate::theme::Theme;

/// Options for `veyrheim make:mapper`.
#[derive(Debug, Clone)]
pub struct MakeMapperOptions {
    /// Resource name in `PascalCase` (e.g. `Article`).
    pub name: String,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Resource fields to map between ORM `entity::Model` and API contract.
    pub fields: Vec<FieldSpec>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeMapperOptions`] interactively using project index autocomplete and
/// auto-imported non-identifier fields from the matching resource or entity.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
pub fn resolve_mapper_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    theme: Theme,
    name: Option<String>,
    dir: PathBuf,
    fields: Option<String>,
    force: bool,
) -> Result<MakeMapperOptions> {
    let suggestions = index.resource_names();
    let resolved_name = if let Some(n) = name {
        n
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
            TextPrompt::new("Resource name for mapper (PascalCase, e.g. Book)")
                .placeholder("Book")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let resolved_fields = if let Some(csv) = fields {
        FieldSpec::parse_csv(&csv)?
    } else {
        let mut imported: Vec<FieldSpec> = index
            .find_resource(&resolved_name)
            .map(|res| {
                res.fields
                    .iter()
                    .filter(|f| !f.is_identifier && f.name != "id")
                    .map(|f| FieldSpec {
                        name: f.name.clone(),
                        rust_type: f.rust_type.clone(),
                    })
                    .collect()
            })
            .or_else(|| {
                index.find_entity(&resolved_name).map(|ent| {
                    ent.columns
                        .iter()
                        .filter(|c| !c.is_identifier && c.name != "id")
                        .map(|c| FieldSpec {
                            name: c.name.clone(),
                            rust_type: c.rust_type.clone(),
                        })
                        .collect()
                })
            })
            .unwrap_or_default();

        if prompter.is_interactive() {
            if imported.is_empty() {
                imported = prompt_fields_wizard(
                    prompter,
                    index,
                    &["id".to_owned()],
                    FieldWizardMode::Resource,
                    theme,
                )?;
            } else {
                prompter.print_note(&format!(
                    "Imported {} field(s) from `{resolved_name}`.",
                    imported.len()
                ));
                if prompter.confirm("Add any additional mapped fields?", false)? {
                    let existing_names: Vec<String> = imported
                        .iter()
                        .map(|f| f.name.clone())
                        .chain(std::iter::once("id".to_owned()))
                        .collect();
                    let extra = prompt_fields_wizard(
                        prompter,
                        index,
                        &existing_names,
                        FieldWizardMode::Resource,
                        theme,
                    )?;
                    imported.extend(extra);
                }
            }
        }
        imported
    };

    Ok(MakeMapperOptions {
        name: resolved_name,
        dir,
        fields: resolved_fields,
        force,
    })
}

/// Renders the explicit mapper file (`src/<snake>/mapper/mod.rs`) without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_mapper_files(opts: &MakeMapperOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid resource name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "name".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let has_iri = fields.iter().any(|f| f.iri_target().is_some());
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
    for field in &fields {
        if field.iri_target().is_some() {
            let col = field.orm_column_name();
            let _ = writeln!(s, "        {}: Iri::from_id(model.{col}),", field.name);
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
    for field in &fields {
        if field.is_embedded() {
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

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}/mapper/mod.rs")),
        contents: s,
    }])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_mapper_with_iri_and_column_match() {
        let opts = MakeMapperOptions {
            name: "Book".to_owned(),
            dir: PathBuf::from("src"),
            fields: FieldSpec::parse_csv("title:String,author:Iri<Author>").unwrap(),
            force: false,
        };
        let files = generate_mapper_files(&opts).unwrap();
        assert_eq!(files[0].relative_path, Path::new("book/mapper/mod.rs"));
        assert!(
            files[0]
                .contents
                .contains("pub fn to_book(model: entity::Model) -> Book")
        );
        assert!(
            files[0]
                .contents
                .contains("author: Iri::from_id(model.author_id),")
        );
        assert!(
            files[0]
                .contents
                .contains("BookFilterable::Author => entity::Column::AuthorId,")
        );
    }

    #[test]
    fn mapper_handles_default_field_invalid_name_and_non_interactive_missing_name() {
        let files = generate_mapper_files(&MakeMapperOptions {
            name: "Author".to_owned(),
            dir: PathBuf::from("src"),
            fields: Vec::new(),
            force: false,
        })
        .unwrap();
        assert!(files[0].contents.contains("name: model.name,"));
        assert!(!files[0].contents.contains("use veyrheim::Iri;"));

        assert!(
            generate_mapper_files(&MakeMapperOptions {
                name: "123Invalid".to_owned(),
                dir: PathBuf::from("src"),
                fields: Vec::new(),
                force: false,
            })
            .is_err()
        );

        let mut prompter = crate::prompt::NonInteractivePrompter;
        let index = ProjectIndex::default();
        assert!(
            resolve_mapper_interactive(
                &mut prompter,
                &index,
                Theme::plain(),
                None,
                PathBuf::from("src"),
                None,
                false,
            )
            .is_err()
        );
    }
}

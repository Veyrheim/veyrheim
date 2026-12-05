//! Guided field-by-field interactive wizard with a searchable type catalog and `?` help.

use anyhow::Result;

use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::output::Table;
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::FieldSpec;
use crate::theme::Theme;

/// Metadata describing a built-in field type offered by the interactive field wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldTypeInfo {
    /// Short human-friendly alias (for example `string`, `decimal`, `relation`).
    pub alias: &'static str,
    /// Canonical Rust type expression (for example `String`, `Decimal`, `Iri<Target>`).
    pub rust_type: &'static str,
    /// Grouping label displayed in the `?` help table.
    pub category: &'static str,
    /// Short description of the type's semantics and generated filters.
    pub description: &'static str,
    /// `true` when the type requires prompting for a related resource target (e.g. `Iri<Target>`).
    pub needs_target: bool,
}

/// Built-in catalog of field types supported by the interactive field wizard.
pub const FIELD_TYPE_CATALOG: &[FieldTypeInfo] = &[
    FieldTypeInfo {
        alias: "string",
        rust_type: "String",
        category: "Scalar",
        description: "UTF-8 text with partial search filter and min-length validation",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "uuid",
        rust_type: "Uuid",
        category: "Scalar",
        description: "Universally unique identifier (`uuid::Uuid`)",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "i32",
        rust_type: "i32",
        category: "Numeric",
        description: "Signed 32-bit integer with numeric filter and sorting",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "i64",
        rust_type: "i64",
        category: "Numeric",
        description: "Signed 64-bit integer with numeric filter and sorting",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "u32",
        rust_type: "u32",
        category: "Numeric",
        description: "Unsigned 32-bit integer with numeric filter and sorting",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "u64",
        rust_type: "u64",
        category: "Numeric",
        description: "Unsigned 64-bit integer with numeric filter and sorting",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "f64",
        rust_type: "f64",
        category: "Numeric",
        description: "64-bit IEEE floating-point number",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "decimal",
        rust_type: "Decimal",
        category: "Numeric",
        description: "Exact decimal number (`rust_decimal::Decimal`) with range filter",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "bool",
        rust_type: "bool",
        category: "Boolean/JSON",
        description: "Boolean flag with boolean query filter",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "json",
        rust_type: "serde_json::Value",
        category: "Boolean/JSON",
        description: "Arbitrary JSON document (`serde_json::Value`)",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "array",
        rust_type: "Vec<String>",
        category: "Boolean/JSON",
        description: "List of UTF-8 strings (`Vec<String>`)",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "datetime",
        rust_type: "DateTime<Utc>",
        category: "Temporal",
        description: "UTC timestamp (`chrono::DateTime<Utc>`) with date filter",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "date",
        rust_type: "NaiveDate",
        category: "Temporal",
        description: "Calendar date without timezone (`chrono::NaiveDate`)",
        needs_target: false,
    },
    FieldTypeInfo {
        alias: "relation",
        rust_type: "Iri<Target>",
        category: "Relation",
        description: "JSON-LD IRI reference to another resource (`Iri<Target>`)",
        needs_target: true,
    },
    FieldTypeInfo {
        alias: "embedded",
        rust_type: "Embedded<Target>",
        category: "Relation",
        description: "Inline embedded representation of another resource (`Embedded<Target>`)",
        needs_target: true,
    },
];

/// Context controlling which field types and suggestions the wizard exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldWizardMode {
    /// API resource contract (`#[derive(ApiResource)]`).
    Resource,
    /// `SeaORM` database entity (`#[derive(DeriveEntityModel)]`).
    Entity,
    /// Input/output DTO struct (no resource relation suggestions).
    Dto,
}

/// Resolves a user-entered alias, Rust type name, or common synonym to a catalog entry.
pub fn resolve_field_type_alias(raw: &str) -> Option<&'static FieldTypeInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(found) = FIELD_TYPE_CATALOG.iter().find(|info| {
        info.alias.eq_ignore_ascii_case(trimmed) || info.rust_type.eq_ignore_ascii_case(trimmed)
    }) {
        return Some(found);
    }

    let canonical_alias = match trimmed.to_ascii_lowercase().as_str() {
        "text" | "str" | "varchar" => "string",
        "int" | "integer" => "i32",
        "bigint" => "i64",
        "float" | "double" => "f64",
        "boolean" => "bool",
        "iri" => "relation",
        "timestamp" | "timestamptz" => "datetime",
        "vec" | "list" => "array",
        _ => return None,
    };

    FIELD_TYPE_CATALOG
        .iter()
        .find(|info| info.alias == canonical_alias)
}

/// Renders the catalog of supported field types as a styled (or plain) table for `?` help.
pub fn render_field_types_table(theme: Theme) -> String {
    let mut table = Table::new(["Alias", "Rust Type", "Category", "Description"]);
    for info in FIELD_TYPE_CATALOG {
        table.add_row([info.alias, info.rust_type, info.category, info.description]);
    }
    table.render_styled(theme)
}

/// Builds autocomplete suggestions for the field type prompt based on the project index and mode.
pub fn build_type_suggestions(index: &ProjectIndex, mode: FieldWizardMode) -> Vec<String> {
    let mut suggestions = Vec::new();
    let mut push_unique = |value: String| {
        if !suggestions.contains(&value) {
            suggestions.push(value);
        }
    };

    for info in FIELD_TYPE_CATALOG {
        if mode == FieldWizardMode::Dto && info.needs_target {
            continue;
        }
        if !info.needs_target {
            push_unique(info.rust_type.to_owned());
        }
        push_unique(info.alias.to_owned());
    }

    if mode != FieldWizardMode::Dto {
        for resource in index.resource_names() {
            push_unique(format!("Iri<{resource}>"));
            push_unique(format!("Embedded<{resource}>"));
        }
    }

    suggestions
}

/// Runs the guided field-by-field interactive wizard, returning all newly defined fields.
///
/// Immediately returns an empty `Vec` when `prompter.is_interactive()` is `false`.
///
/// # Errors
///
/// Returns an error if the underlying prompter encounters an I/O failure or user cancellation.
pub fn prompt_fields_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    existing_field_names: &[String],
    mode: FieldWizardMode,
    theme: Theme,
) -> Result<Vec<FieldSpec>> {
    if !prompter.is_interactive() {
        return Ok(Vec::new());
    }

    let suggestions = build_type_suggestions(index, mode);
    let resource_suggestions = index.resource_names();
    let mut collected: Vec<FieldSpec> = Vec::new();

    loop {
        let taken: Vec<String> = existing_field_names
            .iter()
            .cloned()
            .chain(collected.iter().map(|f| f.name.clone()))
            .collect();

        let name_validator = move |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(());
            }
            let snake = to_snake_case(trimmed);
            if snake == "id" {
                return Err("field `id` is generated automatically".to_owned());
            }
            if !is_valid_rust_ident(&snake) {
                return Err(format!("`{trimmed}` is not a valid Rust field identifier"));
            }
            if taken.iter().any(|existing| existing == &snake) {
                return Err(format!("field `{snake}` already exists"));
            }
            Ok(())
        };

        let raw_name = prompter.text_with_options(
            TextPrompt::new("New field name (press <Enter> to stop adding fields)")
                .default("")
                .placeholder("e.g. title, price, author")
                .validator(&name_validator),
        )?;

        let trimmed_name = raw_name.trim();
        if trimmed_name.is_empty() {
            break;
        }
        let field_name = to_snake_case(trimmed_name);

        let mut resolved_type = prompt_field_type(
            prompter,
            &field_name,
            &suggestions,
            &resource_suggestions,
            theme,
        )?;

        if !resolved_type.starts_with("Option<") {
            let nullable = prompter.confirm(
                &format!("Can `{field_name}` be nullable (Option<{resolved_type}>)?"),
                false,
            )?;
            if nullable {
                resolved_type = format!("Option<{resolved_type}>");
            }
        }

        prompter.print_note(&format!("+ {field_name}: {resolved_type}"));
        collected.push(FieldSpec {
            name: field_name,
            rust_type: resolved_type,
        });
    }

    Ok(collected)
}

fn prompt_field_type(
    prompter: &mut dyn Prompter,
    field_name: &str,
    suggestions: &[String],
    resource_suggestions: &[String],
    theme: Theme,
) -> Result<String> {
    let type_label = format!("Field type for `{field_name}` (enter ? to see all types)");
    loop {
        let raw_type = prompter.text_with_options(
            TextPrompt::new(&type_label)
                .default("String")
                .suggestions(suggestions),
        )?;
        let trimmed = raw_type.trim();
        if trimmed == "?" {
            prompter.print_block(&render_field_types_table(theme));
            continue;
        }

        if let Some(info) = resolve_field_type_alias(trimmed) {
            if info.needs_target {
                let target = prompt_related_resource(prompter, field_name, resource_suggestions)?;
                let wrapper = if info.alias == "embedded" {
                    "Embedded"
                } else {
                    "Iri"
                };
                return Ok(format!("{wrapper}<{target}>"));
            }
            return Ok(info.rust_type.to_owned());
        }

        if trimmed.eq_ignore_ascii_case("iri") {
            let target = prompt_related_resource(prompter, field_name, resource_suggestions)?;
            return Ok(format!("Iri<{target}>"));
        }
        if trimmed.eq_ignore_ascii_case("embedded") {
            let target = prompt_related_resource(prompter, field_name, resource_suggestions)?;
            return Ok(format!("Embedded<{target}>"));
        }

        if syn::parse_str::<syn::Type>(trimmed).is_ok() {
            return Ok(trimmed.to_owned());
        }

        prompter.print_note(&format!(
            "Invalid Rust type `{trimmed}` (enter `?` to see built-in types)"
        ));
    }
}

fn prompt_related_resource(
    prompter: &mut dyn Prompter,
    field_name: &str,
    resource_suggestions: &[String],
) -> Result<String> {
    let validator = |raw: &str| {
        let pascal = to_pascal_case(raw.trim());
        if is_valid_rust_ident(&pascal) {
            Ok(())
        } else {
            Err(format!("`{raw}` is not a valid resource identifier"))
        }
    };
    let label = format!("Related resource for `{field_name}`");
    let target = prompter.text_with_options(
        TextPrompt::new(&label)
            .placeholder("e.g. Author")
            .suggestions(resource_suggestions)
            .validator(&validator),
    )?;
    Ok(to_pascal_case(target.trim()))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::project_index::IndexedResource;
    use crate::prompt::{IoPrompter, NonInteractivePrompter};

    use super::*;

    fn sample_index() -> ProjectIndex {
        ProjectIndex {
            resources: vec![IndexedResource {
                short_name: "Author".to_owned(),
                struct_name: "Author".to_owned(),
                module_name: "author".to_owned(),
                file_path: "src/author/mod.rs".into(),
                base_path: "/api/authors".to_owned(),
                id_type: "Uuid".to_owned(),
                fields: Vec::new(),
                operations: vec!["get".to_owned()],
                has_entity: true,
                has_mapper: true,
                has_provider_dir: true,
                has_processor_dir: true,
            }],
            ..ProjectIndex::default()
        }
    }

    #[test]
    fn resolves_aliases_rust_types_and_synonyms() {
        assert_eq!(
            resolve_field_type_alias("string").unwrap().rust_type,
            "String"
        );
        assert_eq!(
            resolve_field_type_alias("TEXT").unwrap().rust_type,
            "String"
        );
        assert_eq!(resolve_field_type_alias("int").unwrap().rust_type, "i32");
        assert_eq!(
            resolve_field_type_alias("integer").unwrap().rust_type,
            "i32"
        );
        assert_eq!(resolve_field_type_alias("bigint").unwrap().rust_type, "i64");
        assert_eq!(resolve_field_type_alias("float").unwrap().rust_type, "f64");
        assert_eq!(
            resolve_field_type_alias("boolean").unwrap().rust_type,
            "bool"
        );
        assert_eq!(
            resolve_field_type_alias("decimal").unwrap().rust_type,
            "Decimal"
        );
        assert_eq!(
            resolve_field_type_alias("timestamp").unwrap().rust_type,
            "DateTime<Utc>"
        );
        assert_eq!(
            resolve_field_type_alias("date").unwrap().rust_type,
            "NaiveDate"
        );
        assert_eq!(
            resolve_field_type_alias("vec").unwrap().rust_type,
            "Vec<String>"
        );
        assert_eq!(
            resolve_field_type_alias("json").unwrap().rust_type,
            "serde_json::Value"
        );
        assert!(resolve_field_type_alias("iri").unwrap().needs_target);
        assert!(resolve_field_type_alias("relation").unwrap().needs_target);
        assert!(resolve_field_type_alias("embedded").unwrap().needs_target);
        assert!(resolve_field_type_alias("CustomWidget").is_none());
    }

    #[test]
    fn renders_field_types_table_and_builds_mode_suggestions() {
        let plain = render_field_types_table(Theme::plain());
        assert!(plain.contains("Alias"));
        assert!(plain.contains("DateTime<Utc>"));
        assert!(plain.contains("Iri<Target>"));
        assert!(!plain.contains('\x1b'));

        let index = sample_index();
        let res_suggestions = build_type_suggestions(&index, FieldWizardMode::Resource);
        assert!(res_suggestions.contains(&"Iri<Author>".to_owned()));
        assert!(res_suggestions.contains(&"Embedded<Author>".to_owned()));
        assert!(res_suggestions.contains(&"Decimal".to_owned()));

        let dto_suggestions = build_type_suggestions(&index, FieldWizardMode::Dto);
        assert!(!dto_suggestions.contains(&"Iri<Author>".to_owned()));
        assert!(!dto_suggestions.contains(&"relation".to_owned()));
    }

    #[test]
    fn interactive_wizard_supports_help_relations_nullability_and_validation() {
        // Flow:
        // 1. Enter "id" -> rejected, retry "title" -> type "?" (prints table) -> "string" -> nullable "n"
        // 2. Enter "author" -> type "relation" -> target "author" -> nullable "y"
        // 3. Enter "published_at" -> type "Option<DateTime<Utc>>" (skips nullable prompt)
        // 4. Enter blank to stop
        let input = Cursor::new(
            "id\ntitle\n?\nstring\nn\nauthor\nrelation\nauthor\ny\npublished_at\nOption<DateTime<Utc>>\n\n",
        );
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);
        let index = sample_index();

        let fields = prompt_fields_wizard(
            &mut prompter,
            &index,
            &["existing_field".to_owned()],
            FieldWizardMode::Resource,
            Theme::plain(),
        )
        .unwrap();

        assert_eq!(
            fields,
            vec![
                FieldSpec {
                    name: "title".to_owned(),
                    rust_type: "String".to_owned(),
                },
                FieldSpec {
                    name: "author".to_owned(),
                    rust_type: "Option<Iri<Author>>".to_owned(),
                },
                FieldSpec {
                    name: "published_at".to_owned(),
                    rust_type: "Option<DateTime<Utc>>".to_owned(),
                },
            ]
        );

        let rendered = String::from_utf8(output).unwrap();
        assert!(rendered.contains("field `id` is generated automatically"));
        assert!(rendered.contains("DateTime<Utc>"));
        assert!(rendered.contains("+ title: String"));
        assert!(rendered.contains("+ author: Option<Iri<Author>>"));
    }

    #[test]
    fn non_interactive_wizard_returns_empty() {
        let mut prompter = NonInteractivePrompter;
        let fields = prompt_fields_wizard(
            &mut prompter,
            &ProjectIndex::default(),
            &[],
            FieldWizardMode::Resource,
            Theme::plain(),
        )
        .unwrap();
        assert_eq!(fields, Vec::<FieldSpec>::new());
    }
}

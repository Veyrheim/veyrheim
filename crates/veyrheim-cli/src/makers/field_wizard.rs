//! Guided field-by-field interactive wizard with a searchable type catalog and `?` help.

use anyhow::Result;

use crate::naming::{is_valid_rust_ident, pluralize, to_pascal_case, to_snake_case};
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
///
/// Emits only the canonical lowercase alias for each catalog entry (never duplicating Rust type
/// names alongside aliases). For [`FieldWizardMode::Resource`] and [`FieldWizardMode::Entity`],
/// also appends `Iri<Resource>` and `Embedded<Resource>` suggestions for discovered resources.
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

struct FieldTypeRule {
    prefixes: &'static [&'static str],
    suffixes: &'static [&'static str],
    exact: &'static [&'static str],
    candidates: &'static [&'static str],
}

impl FieldTypeRule {
    fn matches_exact(&self, snake: &str) -> bool {
        self.exact.contains(&snake)
    }

    fn matches_affix(&self, snake: &str) -> bool {
        self.prefixes.iter().any(|p| snake.starts_with(p))
            || self.suffixes.iter().any(|s| snake.ends_with(s))
    }

    fn resolve(&self, available_aliases: &[&str], prefer_jsonb: bool) -> Option<&'static str> {
        if self.candidates == ["json"] && prefer_jsonb && available_aliases.contains(&"jsonb") {
            return Some("jsonb");
        }
        self.candidates
            .iter()
            .copied()
            .find(|alias| available_aliases.contains(alias))
    }
}

const DATETIME_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_at", "_timestamp"],
    exact: &["timestamp"],
    candidates: &["datetime"],
};

const DATE_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_date"],
    exact: &["date", "birthday", "dob", "starts_on", "ends_on"],
    candidates: &["date"],
};

const TIME_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_time"],
    exact: &["time"],
    candidates: &["time"],
};

const BOOLEAN_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[
        "is_", "has_", "can_", "should_", "was_", "allow_", "enable_",
    ],
    suffixes: &[],
    exact: &[
        "active",
        "enabled",
        "disabled",
        "published",
        "verified",
        "archived",
        "deleted",
        "featured",
        "visible",
        "public",
        "private",
        "completed",
        "confirmed",
        "approved",
        "starred",
        "pinned",
        "locked",
        "default",
        "admin",
    ],
    candidates: &["boolean", "bool"],
};

const UUID_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_uuid", "_guid"],
    exact: &[
        "uuid",
        "guid",
        "external_id",
        "correlation_id",
        "trace_id",
        "tenant_id",
        "request_id",
    ],
    candidates: &["uuid"],
};

const DECIMAL_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &[
        "_price",
        "_amount",
        "_cost",
        "_total",
        "_subtotal",
        "_balance",
        "_rate",
        "_tax",
        "_discount",
        "_salary",
        "_fee",
        "_budget",
        "_revenue",
    ],
    exact: &[
        "price", "amount", "cost", "total", "subtotal", "balance", "rate", "tax", "discount",
        "salary", "fee", "budget", "revenue",
    ],
    candidates: &["decimal"],
};

const FLOAT_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_ratio", "_percent", "_percentage"],
    exact: &[
        "latitude",
        "longitude",
        "lat",
        "lng",
        "lon",
        "weight",
        "height",
        "width",
        "depth",
        "distance",
        "ratio",
        "percentage",
        "percent",
        "temperature",
        "altitude",
        "speed",
    ],
    candidates: &["float", "f64"],
};

const INTEGER_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &[
        "_count",
        "_year",
        "_qty",
        "_quantity",
        "_pages",
        "_rating",
        "_score",
        "_rank",
        "_position",
        "_order",
        "_port",
        "_days",
        "_hours",
        "_minutes",
        "_seconds",
        "_ms",
        "_size",
    ],
    exact: &[
        "count",
        "quantity",
        "qty",
        "age",
        "year",
        "pages",
        "rating",
        "position",
        "sort_order",
        "rank",
        "priority",
        "score",
        "views",
        "likes",
        "stock",
        "port",
        "limit",
        "offset",
        "duration",
        "level",
        "retries",
        "attempts",
    ],
    candidates: &["integer", "i32"],
};

const TEXT_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &[
        "_description",
        "_content",
        "_body",
        "_notes",
        "_html",
        "_markdown",
    ],
    exact: &[
        "description",
        "content",
        "body",
        "bio",
        "biography",
        "summary",
        "notes",
        "note",
        "comment",
        "message",
        "html",
        "markdown",
        "details",
        "excerpt",
        "text",
    ],
    candidates: &["text"],
};

const JSON_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &[
        "_json",
        "_meta",
        "_metadata",
        "_config",
        "_settings",
        "_payload",
        "_data",
    ],
    exact: &[
        "metadata",
        "meta",
        "payload",
        "config",
        "settings",
        "options",
        "attributes",
        "extra",
        "properties",
        "schema",
        "json",
    ],
    candidates: &["json"],
};

const ARRAY_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &[],
    exact: &[
        "tags",
        "labels",
        "roles",
        "scopes",
        "keywords",
        "permissions",
    ],
    candidates: &["array", "json"],
};

const BLOB_RULE: FieldTypeRule = FieldTypeRule {
    prefixes: &[],
    suffixes: &["_bytes", "_blob"],
    exact: &["blob", "bytes", "binary", "file_data", "content_bytes"],
    candidates: &["blob"],
};

const ORDERED_FIELD_TYPE_RULES: &[FieldTypeRule] = &[
    DATETIME_RULE,
    DATE_RULE,
    TIME_RULE,
    BOOLEAN_RULE,
    UUID_RULE,
    DECIMAL_RULE,
    FLOAT_RULE,
    INTEGER_RULE,
    TEXT_RULE,
    JSON_RULE,
    ARRAY_RULE,
    BLOB_RULE,
];

/// Checks whether `field_name` matches any known target entity/resource name (singular or plural).
///
/// Normalizes `field_name` to `snake_case`, stripping a trailing `_id` for singular checks.
/// Skips `self_name` case-insensitively. Returns `Some((target, is_plural))`.
#[must_use]
pub fn infer_relation_match(
    field_name: &str,
    known_targets: &[String],
    self_name: Option<&str>,
) -> Option<(String, bool)> {
    let snake = to_snake_case(field_name);
    let stem = snake.strip_suffix("_id").unwrap_or(&snake);

    for target in known_targets {
        if self_name.is_some_and(|s| s.eq_ignore_ascii_case(target)) {
            continue;
        }
        let t_snake = to_snake_case(target);
        let t_plural = pluralize(&t_snake);
        if stem == t_snake {
            return Some((target.clone(), false));
        }
        if snake == t_plural {
            return Some((target.clone(), true));
        }
    }

    None
}

/// Infers the most likely field type alias from a field name, available catalog aliases,
/// and known target entities/resources.
#[must_use]
pub fn infer_default_field_type(
    field_name: &str,
    available_aliases: &[&str],
    known_targets: &[String],
    self_name: Option<&str>,
    prefer_jsonb: bool,
) -> &'static str {
    let snake = to_snake_case(field_name);

    if available_aliases.contains(&"relation")
        && infer_relation_match(&snake, known_targets, self_name).is_some()
    {
        return "relation";
    }

    for rule in ORDERED_FIELD_TYPE_RULES {
        if rule.matches_exact(&snake)
            && let Some(resolved) = rule.resolve(available_aliases, prefer_jsonb)
        {
            return resolved;
        }
    }

    for rule in ORDERED_FIELD_TYPE_RULES {
        if rule.matches_affix(&snake)
            && let Some(resolved) = rule.resolve(available_aliases, prefer_jsonb)
        {
            return resolved;
        }
    }

    "string"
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
            mode,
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
    mode: FieldWizardMode,
    suggestions: &[String],
    resource_suggestions: &[String],
    theme: Theme,
) -> Result<String> {
    let available_aliases: Vec<&str> = FIELD_TYPE_CATALOG
        .iter()
        .filter(|info| !(mode == FieldWizardMode::Dto && info.needs_target))
        .map(|info| info.alias)
        .collect();
    let default_type = infer_default_field_type(
        field_name,
        &available_aliases,
        resource_suggestions,
        None,
        false,
    );
    let default_target =
        infer_relation_match(field_name, resource_suggestions, None).map(|(target, _)| target);
    let type_label = format!("Field type for `{field_name}` (enter ? to see all types)");
    loop {
        let raw_type = prompter.text_with_options(
            TextPrompt::new(&type_label)
                .default(default_type)
                .suggestions(suggestions),
        )?;
        let trimmed = raw_type.trim();
        if trimmed == "?" {
            prompter.print_block(&render_field_types_table(theme));
            continue;
        }

        if let Some(info) = resolve_field_type_alias(trimmed) {
            if info.needs_target {
                let target = prompt_related_resource(
                    prompter,
                    field_name,
                    resource_suggestions,
                    default_target.as_deref(),
                )?;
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
            let target = prompt_related_resource(
                prompter,
                field_name,
                resource_suggestions,
                default_target.as_deref(),
            )?;
            return Ok(format!("Iri<{target}>"));
        }
        if trimmed.eq_ignore_ascii_case("embedded") {
            let target = prompt_related_resource(
                prompter,
                field_name,
                resource_suggestions,
                default_target.as_deref(),
            )?;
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
    default_target: Option<&str>,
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
    let mut prompt = TextPrompt::new(&label)
        .placeholder("e.g. Author")
        .suggestions(resource_suggestions)
        .validator(&validator);
    if let Some(default) = default_target {
        prompt = prompt.default(default);
    }
    let target = prompter.text_with_options(prompt)?;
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
        assert!(res_suggestions.contains(&"decimal".to_owned()));
        assert!(res_suggestions.contains(&"string".to_owned()));
        assert!(!res_suggestions.contains(&"String".to_owned()));
        assert!(!res_suggestions.contains(&"Decimal".to_owned()));
        assert!(!res_suggestions.contains(&"Uuid".to_owned()));

        let dto_suggestions = build_type_suggestions(&index, FieldWizardMode::Dto);
        assert!(!dto_suggestions.contains(&"Iri<Author>".to_owned()));
        assert!(!dto_suggestions.contains(&"relation".to_owned()));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn infers_default_field_types_and_relation_matches() {
        let entity_aliases = [
            "string", "text", "integer", "bigint", "float", "decimal", "boolean", "datetime",
            "date", "time", "uuid", "json", "jsonb", "array", "blob", "relation",
        ];
        let sqlite_aliases = [
            "string", "text", "integer", "bigint", "float", "decimal", "boolean", "datetime",
            "date", "time", "uuid", "json", "blob", "relation",
        ];
        let resource_aliases = [
            "string", "uuid", "i32", "i64", "u32", "u64", "f64", "decimal", "bool", "json",
            "array", "datetime", "date", "relation", "embedded",
        ];
        let targets = vec!["Author".to_owned(), "Book".to_owned()];

        assert_eq!(
            infer_relation_match("author", &targets, Some("Book")),
            Some(("Author".to_owned(), false))
        );
        assert_eq!(
            infer_relation_match("author_id", &targets, Some("Book")),
            Some(("Author".to_owned(), false))
        );
        assert_eq!(
            infer_relation_match("books", &targets, Some("Author")),
            Some(("Book".to_owned(), true))
        );
        assert_eq!(infer_relation_match("book", &targets, Some("Book")), None);

        assert_eq!(
            infer_default_field_type("createdAt", &entity_aliases, &targets, Some("Book"), true),
            "datetime"
        );
        assert_eq!(
            infer_default_field_type("updated_at", &entity_aliases, &targets, Some("Book"), true),
            "datetime"
        );
        assert_eq!(
            infer_default_field_type("birth_date", &entity_aliases, &targets, Some("Book"), true),
            "date"
        );
        assert_eq!(
            infer_default_field_type("start_time", &entity_aliases, &targets, Some("Book"), true),
            "time"
        );
        assert_eq!(
            infer_default_field_type("isActive", &entity_aliases, &targets, Some("Book"), true),
            "boolean"
        );
        assert_eq!(
            infer_default_field_type("isActive", &resource_aliases, &targets, Some("Book"), false),
            "bool"
        );
        assert_eq!(
            infer_default_field_type("external_id", &entity_aliases, &targets, Some("Book"), true),
            "uuid"
        );
        assert_eq!(
            infer_default_field_type("price", &entity_aliases, &targets, Some("Book"), true),
            "decimal"
        );
        assert_eq!(
            infer_default_field_type("latitude", &entity_aliases, &targets, Some("Book"), true),
            "float"
        );
        assert_eq!(
            infer_default_field_type("latitude", &resource_aliases, &targets, Some("Book"), false),
            "f64"
        );
        assert_eq!(
            infer_default_field_type("pages", &entity_aliases, &targets, Some("Book"), true),
            "integer"
        );
        assert_eq!(
            infer_default_field_type("pages", &resource_aliases, &targets, Some("Book"), false),
            "i32"
        );
        assert_eq!(
            infer_default_field_type("description", &entity_aliases, &targets, Some("Book"), true),
            "text"
        );
        assert_eq!(
            infer_default_field_type(
                "description",
                &resource_aliases,
                &targets,
                Some("Book"),
                false
            ),
            "string"
        );
        assert_eq!(
            infer_default_field_type("metadata", &entity_aliases, &targets, Some("Book"), true),
            "jsonb"
        );
        assert_eq!(
            infer_default_field_type("metadata", &sqlite_aliases, &targets, Some("Book"), false),
            "json"
        );
        assert_eq!(
            infer_default_field_type("tags", &entity_aliases, &targets, Some("Book"), true),
            "array"
        );
        assert_eq!(
            infer_default_field_type("tags", &sqlite_aliases, &targets, Some("Book"), false),
            "json"
        );
        assert_eq!(
            infer_default_field_type("file_data", &entity_aliases, &targets, Some("Book"), true),
            "blob"
        );
        assert_eq!(
            infer_default_field_type("author", &entity_aliases, &targets, Some("Book"), true),
            "relation"
        );
        assert_eq!(
            infer_default_field_type("books", &entity_aliases, &targets, Some("Author"), true),
            "relation"
        );
        assert_eq!(
            infer_default_field_type("title", &entity_aliases, &targets, Some("Book"), true),
            "string"
        );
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

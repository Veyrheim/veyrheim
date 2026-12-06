//! Generator for `veyrheim make:processor`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::GeneratedFile;

/// Kind of state processor to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessorKind {
    /// Create (`POST`) processor.
    #[default]
    Create,
    /// Update (`PUT`/`PATCH`) processor.
    Update,
    /// Delete (`DELETE`) processor.
    Delete,
    /// Custom action processor with optional custom input/output DTOs.
    Custom,
    /// Async messenger dispatch processor returning `202 Accepted` style output.
    Messenger,
}

impl ProcessorKind {
    /// Parses a processor kind string (`create`, `update`, `delete`, `custom`, or `messenger`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not recognized.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "create" | "post" => Ok(Self::Create),
            "update" | "put" | "patch" => Ok(Self::Update),
            "delete" | "remove" => Ok(Self::Delete),
            "custom" | "action" => Ok(Self::Custom),
            "messenger" | "async" => Ok(Self::Messenger),
            other => bail!(
                "unknown processor kind `{other}`; expected `create`, `update`, `delete`, `custom`, or `messenger`"
            ),
        }
    }
}

/// Options for `veyrheim make:processor`.
#[derive(Debug, Clone)]
pub struct MakeProcessorOptions {
    /// Target resource name in `PascalCase` (e.g. `Book`).
    pub resource: String,
    /// Processor kind.
    pub kind: ProcessorKind,
    /// Optional explicit processor struct name.
    pub name: Option<String>,
    /// Optional custom input DTO type name.
    pub input_dto: Option<String>,
    /// Optional custom output DTO type name.
    pub output_dto: Option<String>,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Injected state field name (defaults to `db`).
    pub state_field: String,
    /// Injected state Rust type (defaults to `DatabaseConnection`).
    pub state_type: String,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Project-aware interactive wizard for `veyrheim make:processor`.
///
/// Autocompletes existing resources from `index`, displays descriptive processor kind choices,
/// prompts optional custom input/output DTO names for `custom` processors, and infers state
/// defaults from `index`.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn resolve_processor_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    resource: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    input_dto: Option<String>,
    output_dto: Option<String>,
    dir: PathBuf,
    state_field: Option<String>,
    state_type: Option<String>,
    force: bool,
) -> Result<MakeProcessorOptions> {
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
            TextPrompt::new("Target resource name (PascalCase, e.g. Book)")
                .placeholder("Book")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let resolved_kind = match kind {
        Some(raw) => ProcessorKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new("create", "Insert a new resource (`POST`)"),
                SelectItem::new("update", "Update an existing resource (`PUT` / `PATCH`)"),
                SelectItem::new("delete", "Delete an existing resource (`DELETE`)"),
                SelectItem::new(
                    "custom",
                    "Custom action processor with optional input/output DTOs",
                ),
                SelectItem::new(
                    "messenger",
                    "Async message dispatch processor (`202 Accepted`)",
                ),
            ];
            let idx = prompter.select_items("Processor kind", &items, 0)?;
            match idx {
                1 => ProcessorKind::Update,
                2 => ProcessorKind::Delete,
                3 => ProcessorKind::Custom,
                4 => ProcessorKind::Messenger,
                _ => ProcessorKind::Create,
            }
        }
        None => ProcessorKind::Create,
    };

    let resolved_input_dto = match input_dto {
        Some(v) => Some(v),
        None if resolved_kind == ProcessorKind::Custom && prompter.is_interactive() => {
            let raw = prompter.text_with_options(
                TextPrompt::new("Custom input DTO type (blank to use resource)")
                    .default("")
                    .placeholder("e.g. DiscountInput"),
            )?;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(to_pascal_case(trimmed))
            }
        }
        None => None,
    };

    let resolved_output_dto = match output_dto {
        Some(v) => Some(v),
        None if resolved_kind == ProcessorKind::Custom && prompter.is_interactive() => {
            let raw = prompter.text_with_options(
                TextPrompt::new("Custom output DTO type (blank to use resource)")
                    .default("")
                    .placeholder("e.g. DiscountOutput"),
            )?;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(to_pascal_case(trimmed))
            }
        }
        None => None,
    };

    let default_state_type = if index.has_orm {
        "DatabaseConnection".to_owned()
    } else if let Some(first_state) = index.state_types.first() {
        first_state.clone()
    } else {
        "DatabaseConnection".to_owned()
    };
    let default_state_field = if default_state_type == "DatabaseConnection" {
        "db".to_owned()
    } else {
        "store".to_owned()
    };

    Ok(MakeProcessorOptions {
        resource: resolved_resource,
        kind: resolved_kind,
        name,
        input_dto: resolved_input_dto,
        output_dto: resolved_output_dto,
        dir,
        state_field: state_field.unwrap_or(default_state_field),
        state_type: state_type.unwrap_or(default_state_type),
        force,
    })
}

/// Renders the processor source file without touching disk.
///
/// # Errors
///
/// Returns an error if the resource or processor name is invalid.
pub fn generate_processor_files(opts: &MakeProcessorOptions) -> Result<Vec<GeneratedFile>> {
    let res_pascal = to_pascal_case(&opts.resource);
    if !is_valid_rust_ident(&res_pascal) {
        bail!("invalid resource name `{}`", opts.resource);
    }
    let res_snake = to_snake_case(&res_pascal);

    let default_name = match opts.kind {
        ProcessorKind::Create => format!("Create{res_pascal}Processor"),
        ProcessorKind::Update => format!("Update{res_pascal}Processor"),
        ProcessorKind::Delete => format!("Delete{res_pascal}Processor"),
        ProcessorKind::Custom => format!("Custom{res_pascal}Processor"),
        ProcessorKind::Messenger => format!("Dispatch{res_pascal}Processor"),
    };
    let proc_name = opts.name.as_deref().map_or(default_name, to_pascal_case);
    if !is_valid_rust_ident(&proc_name) {
        bail!("invalid processor name `{proc_name}`");
    }

    let file_stem = match opts.kind {
        ProcessorKind::Create if opts.name.is_none() => "create".to_owned(),
        ProcessorKind::Update if opts.name.is_none() => "update".to_owned(),
        ProcessorKind::Delete if opts.name.is_none() => "delete".to_owned(),
        ProcessorKind::Messenger if opts.name.is_none() => "dispatch".to_owned(),
        _ => to_snake_case(&proc_name),
    };

    let state_field = &opts.state_field;
    let state_type = &opts.state_type;
    let sea_orm_import = if state_type == "DatabaseConnection" {
        "use sea_orm::DatabaseConnection;\n"
    } else {
        ""
    };

    let input_ty = opts.input_dto.as_deref().unwrap_or(&res_pascal);
    let output_ty = opts.output_dto.as_deref().unwrap_or(&res_pascal);
    let custom_generics = opts.input_dto.is_some() || opts.output_dto.is_some();

    let impl_header = if custom_generics {
        format!("impl Processor<{res_pascal}, {input_ty}, {output_ty}> for {proc_name}")
    } else {
        format!("impl Processor<{res_pascal}> for {proc_name}")
    };

    let dto_stubs = if custom_generics {
        let mut stubs = String::new();
        if let Some(in_ty) = &opts.input_dto {
            let _ = write!(
                stubs,
                "/// Input DTO for [`{proc_name}`].\n#[derive(Debug, serde::Deserialize)]\npub struct {in_ty} {{\n    // Add input fields here.\n}}\n\n"
            );
        }
        if let Some(out_ty) = &opts.output_dto {
            let _ = write!(
                stubs,
                "/// Output DTO for [`{proc_name}`].\n#[derive(Debug, serde::Serialize)]\npub struct {out_ty} {{\n    // Add output fields here.\n}}\n\n"
            );
        }
        stubs
    } else {
        String::new()
    };

    let body = match opts.kind {
        ProcessorKind::Delete => {
            format!(
                "        let _state = &self.{state_field};\n        let _ = data;\n        Ok(None)"
            )
        }
        ProcessorKind::Messenger => format!(
            "        let _state = &self.{state_field};\n        tracing::info!(resource = \"{res_pascal}\", \"dispatching async message\");\n        let _ = data;\n        Ok(None)"
        ),
        ProcessorKind::Create | ProcessorKind::Update | ProcessorKind::Custom => {
            if custom_generics {
                format!(
                    "        let _state = &self.{state_field};\n        let _ = data;\n        todo!(\"implement `{proc_name}`\")"
                )
            } else {
                format!("        let _state = &self.{state_field};\n        Ok(Some(data))")
            }
        }
    };

    let contents = format!(
        r"//! State processor `{proc_name}` for [`{res_pascal}`].

{sea_orm_import}use veyrheim::{{ApiError, ProcessContext, Processor, processor}};

use crate::{res_snake}::{res_pascal};

{dto_stubs}/// Processes `{res_pascal}` mutations.
#[processor({state_field}: {state_type})]
{impl_header} {{
    async fn process(
        &self,
        data: {input_ty},
        _ctx: &ProcessContext<{res_pascal}>,
    ) -> Result<Option<{output_ty}>, ApiError> {{
{body}
    }}
}}
"
    );

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{res_snake}/processor/{file_stem}.rs")),
        contents,
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_custom_dto_and_messenger_processors() {
        let custom = generate_processor_files(&MakeProcessorOptions {
            resource: "Book".to_owned(),
            kind: ProcessorKind::Custom,
            name: Some("ApplyDiscountProcessor".to_owned()),
            input_dto: Some("DiscountInput".to_owned()),
            output_dto: Some("DiscountOutput".to_owned()),
            dir: PathBuf::from("src"),
            state_field: "db".to_owned(),
            state_type: "DatabaseConnection".to_owned(),
            force: false,
        })
        .unwrap();
        assert!(custom[0].contents.contains(
            "impl Processor<Book, DiscountInput, DiscountOutput> for ApplyDiscountProcessor"
        ));

        let messenger = generate_processor_files(&MakeProcessorOptions {
            resource: "Book".to_owned(),
            kind: ProcessorKind::Messenger,
            name: None,
            input_dto: None,
            output_dto: None,
            dir: PathBuf::from("src"),
            state_field: "db".to_owned(),
            state_type: "DatabaseConnection".to_owned(),
            force: false,
        })
        .unwrap();
        assert!(messenger[0].contents.contains("dispatching async message"));
    }

    #[test]
    fn processor_parses_kinds_generates_crud_variants_and_rejects_invalid_inputs() {
        assert_eq!(ProcessorKind::parse("post").unwrap(), ProcessorKind::Create);
        assert_eq!(
            ProcessorKind::parse("patch").unwrap(),
            ProcessorKind::Update
        );
        assert_eq!(
            ProcessorKind::parse("remove").unwrap(),
            ProcessorKind::Delete
        );
        assert_eq!(
            ProcessorKind::parse("action").unwrap(),
            ProcessorKind::Custom
        );
        assert_eq!(
            ProcessorKind::parse("async").unwrap(),
            ProcessorKind::Messenger
        );
        assert!(ProcessorKind::parse("bogus").is_err());

        for (kind, expected_path) in [
            (ProcessorKind::Create, "book/processor/create.rs"),
            (ProcessorKind::Update, "book/processor/update.rs"),
            (ProcessorKind::Delete, "book/processor/delete.rs"),
        ] {
            let files = generate_processor_files(&MakeProcessorOptions {
                resource: "Book".to_owned(),
                kind,
                name: None,
                input_dto: None,
                output_dto: None,
                dir: PathBuf::from("src"),
                state_field: "store".to_owned(),
                state_type: "BookStore".to_owned(),
                force: false,
            })
            .unwrap();
            assert_eq!(files[0].relative_path, PathBuf::from(expected_path));
            assert!(
                !files[0]
                    .contents
                    .contains("use sea_orm::DatabaseConnection;")
            );
        }

        assert!(
            generate_processor_files(&MakeProcessorOptions {
                resource: "123Bad".to_owned(),
                kind: ProcessorKind::Create,
                name: None,
                input_dto: None,
                output_dto: None,
                dir: PathBuf::from("src"),
                state_field: "db".to_owned(),
                state_type: "DatabaseConnection".to_owned(),
                force: false,
            })
            .is_err()
        );
        assert!(
            generate_processor_files(&MakeProcessorOptions {
                resource: "Book".to_owned(),
                kind: ProcessorKind::Create,
                name: Some("123Bad".to_owned()),
                input_dto: None,
                output_dto: None,
                dir: PathBuf::from("src"),
                state_field: "db".to_owned(),
                state_type: "DatabaseConnection".to_owned(),
                force: false,
            })
            .is_err()
        );

        let mut prompter = crate::prompt::NonInteractivePrompter;
        let index = ProjectIndex::default();
        assert!(
            resolve_processor_wizard(
                &mut prompter,
                &index,
                None,
                None,
                None,
                None,
                None,
                PathBuf::from("src"),
                None,
                None,
                false,
            )
            .is_err()
        );
    }
}

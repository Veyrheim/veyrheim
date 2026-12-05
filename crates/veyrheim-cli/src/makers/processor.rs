//! Generator for `veyrheim make:processor`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::Prompter;
use crate::scaffold_resource::{GeneratedFile, write_generated_files};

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

/// Resolves [`MakeProcessorOptions`] interactively when flags are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_processor_interactive(
    prompter: &mut dyn Prompter,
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
    let resolved_resource = match resource {
        Some(r) => r,
        None => prompter.text("Target resource name (PascalCase, e.g. Book)", None)?,
    };
    let resolved_kind = match kind {
        Some(raw) => ProcessorKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx = prompter.select(
                "Processor kind",
                &["create", "update", "delete", "custom", "messenger"],
                0,
            )?;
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

    Ok(MakeProcessorOptions {
        resource: resolved_resource,
        kind: resolved_kind,
        name,
        input_dto,
        output_dto,
        dir,
        state_field: state_field.unwrap_or_else(|| "db".to_owned()),
        state_type: state_type.unwrap_or_else(|| "DatabaseConnection".to_owned()),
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

/// Writes the generated processor file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_processor(opts: &MakeProcessorOptions) -> Result<MakerOutput> {
    let files = generate_processor_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let res_snake = to_snake_case(&to_pascal_case(&opts.resource));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Export the processor in `src/{res_snake}/processor/mod.rs` and bind it in `#[api(operations(...))]`."
        )],
    );
    Ok(output)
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
}

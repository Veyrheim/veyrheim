//! Generator for `veyrheim make:dto`.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::field_wizard::{FieldWizardMode, prompt_fields_wizard};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile};
use crate::theme::Theme;

/// Kind of DTO structs to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DtoKind {
    /// Deserialized & validated input DTO (`Deserialize`, `garde::Validate`).
    Input,
    /// Serialized output DTO (`Serialize`).
    Output,
    /// Both input and output DTOs in one module.
    #[default]
    Both,
}

impl DtoKind {
    /// Parses a DTO kind string (`input`, `output`, or `both`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not recognized.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "input" | "in" => Ok(Self::Input),
            "output" | "out" => Ok(Self::Output),
            "both" | "all" => Ok(Self::Both),
            other => bail!("unknown DTO kind `{other}`; expected `input`, `output`, or `both`"),
        }
    }
}

/// Options for `veyrheim make:dto`.
#[derive(Debug, Clone)]
pub struct MakeDtoOptions {
    /// Base DTO name in `PascalCase` (e.g. `Discount` -> `DiscountInput` / `DiscountOutput`).
    pub name: String,
    /// Optional target resource folder (`src/<resource>/dto/<name>.rs`), or `src/dto/<name>.rs`.
    pub resource: Option<String>,
    /// Whether to generate input, output, or both DTOs.
    pub kind: DtoKind,
    /// Fields to include on the generated DTO struct(s).
    pub fields: Vec<FieldSpec>,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeDtoOptions`] interactively using project autocomplete and the field wizard.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_dto_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    theme: Theme,
    name: Option<String>,
    resource: Option<String>,
    kind: Option<String>,
    fields: Option<String>,
    dir: PathBuf,
    force: bool,
) -> Result<MakeDtoOptions> {
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid DTO identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("DTO base name (PascalCase, e.g. Discount)")
                .placeholder("Discount")
                .validator(&validator),
        )?
    };

    let resolved_resource = match resource {
        Some(r) => {
            let trimmed = r.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        None if prompter.is_interactive() => {
            let suggestions = index.resource_names();
            let raw = prompter.text_with_options(
                TextPrompt::new("Owning resource (blank for shared `src/dto/`)")
                    .default("")
                    .placeholder("e.g. Book")
                    .suggestions(&suggestions),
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

    let resolved_kind = match kind {
        Some(raw) => DtoKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new("both", "Generate both `<Name>Input` and `<Name>Output`"),
                SelectItem::new("input", "Deserialized + validated `<Name>Input` only"),
                SelectItem::new("output", "Serialized `<Name>Output` only"),
            ];
            let idx = prompter.select_items("DTO kind", &items, 0)?;
            match idx {
                1 => DtoKind::Input,
                2 => DtoKind::Output,
                _ => DtoKind::Both,
            }
        }
        None => DtoKind::Both,
    };

    let resolved_fields = match fields {
        Some(csv) => FieldSpec::parse_csv(&csv)?,
        None => prompt_fields_wizard(prompter, index, &[], FieldWizardMode::Dto, theme)?,
    };

    Ok(MakeDtoOptions {
        name: resolved_name,
        resource: resolved_resource,
        kind: resolved_kind,
        fields: resolved_fields,
        dir,
        force,
    })
}

/// Renders the DTO source file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_dto_files(opts: &MakeDtoOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid DTO name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let fields = if opts.fields.is_empty() {
        vec![FieldSpec {
            name: "value".to_owned(),
            rust_type: "String".to_owned(),
        }]
    } else {
        opts.fields.clone()
    };

    let mut s = format!("//! Typed DTOs for `{pascal}`.\n\n");
    match opts.kind {
        DtoKind::Input => s.push_str("use serde::Deserialize;\nuse veyrheim::ApiDto;\n\n"),
        DtoKind::Output => s.push_str("use serde::Serialize;\nuse veyrheim::ApiDto;\n\n"),
        DtoKind::Both => {
            s.push_str("use serde::{Deserialize, Serialize};\nuse veyrheim::ApiDto;\n\n");
        }
    }

    if matches!(opts.kind, DtoKind::Input | DtoKind::Both) {
        let _ = writeln!(s, "/// Validated input DTO for `{pascal}`.");
        s.push_str("#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]\n");
        s.push_str("#[garde(allow_unvalidated)]\n");
        let _ = writeln!(s, "pub struct {pascal}Input {{");
        for field in &fields {
            let _ = writeln!(s, "    /// `{}` field.", field.name);
            if field.rust_type == "String" {
                s.push_str("    #[garde(length(min = 1))]\n");
            }
            let _ = writeln!(s, "    pub {}: {},", field.name, field.rust_type);
        }
        s.push_str("}\n");
    }

    if opts.kind == DtoKind::Both {
        s.push('\n');
    }

    if matches!(opts.kind, DtoKind::Output | DtoKind::Both) {
        let _ = writeln!(s, "/// Serialized output DTO for `{pascal}`.");
        s.push_str("#[derive(Debug, Clone, Serialize, ApiDto)]\n");
        let _ = writeln!(s, "pub struct {pascal}Output {{");
        for field in &fields {
            let _ = writeln!(s, "    /// `{}` field.", field.name);
            let _ = writeln!(s, "    pub {}: {},", field.name, field.rust_type);
        }
        s.push_str("}\n");
    }

    let relative_path = if let Some(res) = &opts.resource {
        let res_snake = to_snake_case(&to_pascal_case(res));
        PathBuf::from(format!("{res_snake}/dto/{snake}.rs"))
    } else {
        PathBuf::from(format!("dto/{snake}.rs"))
    };

    Ok(vec![GeneratedFile {
        relative_path,
        contents: s,
    }])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_input_and_output_dtos() {
        let files = generate_dto_files(&MakeDtoOptions {
            name: "Discount".to_owned(),
            resource: Some("Book".to_owned()),
            kind: DtoKind::Both,
            fields: FieldSpec::parse_csv("percent:u8,reason:String").unwrap(),
            dir: PathBuf::from("src"),
            force: false,
        })
        .unwrap();
        assert_eq!(files[0].relative_path, Path::new("book/dto/discount.rs"));
        assert!(files[0].contents.contains("pub struct DiscountInput"));
        assert!(files[0].contents.contains("garde::Validate"));
        assert!(files[0].contents.contains("pub struct DiscountOutput"));
        assert!(
            files[0].contents.contains("serde::Serialize")
                || files[0]
                    .contents
                    .contains("use serde::{Deserialize, Serialize};")
        );
    }

    #[test]
    fn dto_parses_kinds_generates_input_or_output_only_and_rejects_invalid_inputs() {
        assert_eq!(DtoKind::parse("in").unwrap(), DtoKind::Input);
        assert_eq!(DtoKind::parse("out").unwrap(), DtoKind::Output);
        assert_eq!(DtoKind::parse("all").unwrap(), DtoKind::Both);
        assert!(DtoKind::parse("nope").is_err());

        let input_only = generate_dto_files(&MakeDtoOptions {
            name: "Search".to_owned(),
            resource: None,
            kind: DtoKind::Input,
            fields: Vec::new(),
            dir: PathBuf::from("src"),
            force: false,
        })
        .unwrap();
        assert_eq!(input_only[0].relative_path, Path::new("dto/search.rs"));
        assert!(input_only[0].contents.contains("pub struct SearchInput"));
        assert!(!input_only[0].contents.contains("pub struct SearchOutput"));

        let output_only = generate_dto_files(&MakeDtoOptions {
            name: "Summary".to_owned(),
            resource: None,
            kind: DtoKind::Output,
            fields: Vec::new(),
            dir: PathBuf::from("src"),
            force: false,
        })
        .unwrap();
        assert!(output_only[0].contents.contains("pub struct SummaryOutput"));
        assert!(!output_only[0].contents.contains("pub struct SummaryInput"));

        assert!(
            generate_dto_files(&MakeDtoOptions {
                name: "123Invalid".to_owned(),
                resource: None,
                kind: DtoKind::Both,
                fields: Vec::new(),
                dir: PathBuf::from("src"),
                force: false,
            })
            .is_err()
        );

        let mut prompter = crate::prompt::NonInteractivePrompter;
        let index = ProjectIndex::default();
        assert!(
            resolve_dto_interactive(
                &mut prompter,
                &index,
                Theme::plain(),
                None,
                None,
                None,
                None,
                PathBuf::from("src"),
                false,
            )
            .is_err()
        );
    }
}

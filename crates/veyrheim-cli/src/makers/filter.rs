//! Generator for `veyrheim make:filter`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::field_wizard::FIELD_TYPE_CATALOG;
use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{GeneratedFile, write_generated_files};

/// Options for `veyrheim make:filter`.
#[derive(Debug, Clone)]
pub struct MakeFilterOptions {
    /// Custom filter struct name in `PascalCase` (e.g. `RecentBooksFilter`).
    pub name: String,
    /// Query parameter name advertised in OpenAPI and `hydra:search` (e.g. `recent`).
    pub param: String,
    /// Strongly typed parsed value type (defaults to `String`).
    pub value_type: String,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeFilterOptions`] interactively with smart `snake_case` query parameter defaults
/// and Rust value type autocomplete.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
pub fn resolve_filter_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    param: Option<String>,
    value_type: Option<String>,
    dir: PathBuf,
    force: bool,
) -> Result<MakeFilterOptions> {
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid filter identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Custom filter name (PascalCase, e.g. RecentBooksFilter)")
                .placeholder("RecentBooksFilter")
                .validator(&validator),
        )?
    };

    let default_param = to_snake_case(&resolved_name)
        .strip_suffix("_filter")
        .map_or_else(|| to_snake_case(&resolved_name), ToOwned::to_owned);

    let resolved_param = match param {
        Some(p) => p,
        None if prompter.is_interactive() => prompter.text_with_options(
            TextPrompt::new("Query parameter name (snake_case)").default(&default_param),
        )?,
        None => default_param,
    };

    let type_suggestions: Vec<String> = FIELD_TYPE_CATALOG
        .iter()
        .filter(|info| !info.needs_target)
        .map(|info| info.rust_type.to_owned())
        .collect();

    let resolved_value_type = match value_type {
        Some(ty) => ty,
        None if prompter.is_interactive() => prompter.text_with_options(
            TextPrompt::new("Parsed Rust value type")
                .default("String")
                .suggestions(&type_suggestions),
        )?,
        None => "String".to_owned(),
    };

    Ok(MakeFilterOptions {
        name: resolved_name,
        param: resolved_param,
        value_type: resolved_value_type,
        dir,
        force,
    })
}

/// Renders the `veyrheim::CustomFilter` source file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_filter_files(opts: &MakeFilterOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid filter name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let param = &opts.param;
    let value_type = &opts.value_type;

    let parse_body = if value_type == "String" {
        format!("Ok(query.get_one(\"{param}\")?.map(ToOwned::to_owned))")
    } else {
        format!(
            r#"match query.get_one("{param}")? {{
            None => Ok(None),
            Some(raw) => raw
                .parse::<{value_type}>()
                .map(Some)
                .map_err(|err| ApiError::bad_request(format!("Invalid `{param}` filter value: {{err}}"))),
        }}"#
        )
    };

    let contents = format!(
        r#"//! Custom query filter [`{pascal}`] for `{param}`.

use veyrheim::{{ApiError, CustomFilter, FilterQueryParam, QueryParams}};

const PARAMS: &[FilterQueryParam] = &[FilterQueryParam {{
    variable: "{param}",
    property: "{param}",
    required: false,
}}];

/// Custom filter for the `{param}` query parameter.
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl CustomFilter for {pascal} {{
    type Value = {value_type};

    fn query_parameters() -> &'static [FilterQueryParam] {{
        PARAMS
    }}

    fn parse(query: &QueryParams) -> Result<Option<Self::Value>, ApiError> {{
        {parse_body}
    }}
}}
"#
    );

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("filters/{snake}.rs")),
        contents,
    }])
}

/// Writes the generated filter file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_filter(opts: &MakeFilterOptions) -> Result<MakerOutput> {
    let pascal = to_pascal_case(&opts.name);
    let files = generate_filter_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Attach `#[api(custom_filter(name = \"{}\", filter = {pascal}))]` on your resource.",
            opts.param
        )],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_custom_filter() {
        let files = generate_filter_files(&MakeFilterOptions {
            name: "RecentBooksFilter".to_owned(),
            param: "recent_days".to_owned(),
            value_type: "u32".to_owned(),
            dir: PathBuf::from("src"),
            force: false,
        })
        .unwrap();
        assert_eq!(
            files[0].relative_path,
            Path::new("filters/recent_books_filter.rs")
        );
        assert!(
            files[0]
                .contents
                .contains("impl CustomFilter for RecentBooksFilter")
        );
        assert!(files[0].contents.contains("type Value = u32;"));
        assert!(
            files[0]
                .contents
                .contains("fn query_parameters() -> &'static [FilterQueryParam]")
        );
    }
}

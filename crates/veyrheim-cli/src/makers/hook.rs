//! Generator for `veyrheim make:hook`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary, maybe_wire};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::{GeneratedFile, write_generated_files};
use crate::wiring::WireItem;

/// Options for `veyrheim make:hook`.
#[derive(Debug, Clone)]
pub struct MakeHookOptions {
    /// Hook struct name in `PascalCase` (e.g. `AuditHook`).
    pub name: String,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Skip automatic `src/lib.rs` wiring.
    pub no_wire: bool,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeHookOptions`] interactively when flags are omitted.
///
/// # Errors
///
/// Returns an error if the hook name is missing or invalid.
pub fn resolve_hook_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    dir: PathBuf,
    no_wire: bool,
    force: bool,
) -> Result<MakeHookOptions> {
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid hook identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Lifecycle hook name (PascalCase, e.g. AuditHook)")
                .placeholder("AuditHook")
                .validator(&validator),
        )?
    };

    Ok(MakeHookOptions {
        name: resolved_name,
        dir,
        no_wire,
        force,
    })
}

/// Renders the `veyrheim::LifecycleHook` source file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_hook_files(opts: &MakeHookOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid hook name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);

    let contents = format!(
        r#"//! Pipeline [`LifecycleHook`] implementation [`{pascal}`].

use std::future::Future;

use veyrheim::{{ApiError, HookEvent, LifecycleHook, Principal}};

/// Observes or guards Veyrheim request lifecycle stages.
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl LifecycleHook for {pascal} {{
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send {{
        tracing::debug!(
            stage = ?event.stage,
            resource = event.resource.short_name,
            operation = event.operation.name,
            user = event.user.map(Principal::subject),
            "{snake} lifecycle event"
        );
        std::future::ready(Ok(()))
    }}
}}
"#
    );

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}.rs")),
        contents,
    }])
}

/// Writes the generated hook file to `opts.dir` and optionally wires it into `src/lib.rs`.
///
/// # Errors
///
/// Returns an error if validation, writing, or wiring fails.
pub fn create_hook(opts: &MakeHookOptions) -> Result<MakerOutput> {
    let pascal = to_pascal_case(&opts.name);
    let snake = to_snake_case(&pascal);
    let files = generate_hook_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let wire_report = maybe_wire(
        &opts.dir,
        WireItem::Hook {
            mod_name: snake,
            struct_name: pascal,
        },
        opts.no_wire,
    )?;

    let mut output = MakerOutput {
        written,
        wire_report,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[
            "Return `Err(ApiError::...)` from `on_event` to abort a request at any stage."
                .to_owned(),
        ],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_lifecycle_hook() {
        let files = generate_hook_files(&MakeHookOptions {
            name: "AuditHook".to_owned(),
            dir: PathBuf::from("src"),
            no_wire: true,
            force: false,
        })
        .unwrap();
        assert!(
            files[0]
                .contents
                .contains("impl LifecycleHook for AuditHook")
        );
        assert!(
            files[0]
                .contents
                .contains("fn on_event(&self, event: &HookEvent<'_>)")
        );
    }
}

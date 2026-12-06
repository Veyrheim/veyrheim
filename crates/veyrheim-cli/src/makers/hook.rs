//! Generator for `veyrheim make:hook`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::GeneratedFile;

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

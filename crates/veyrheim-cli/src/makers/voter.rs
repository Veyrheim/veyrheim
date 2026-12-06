//! Generator for `veyrheim make:voter`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, TextPrompt};
use crate::scaffold_resource::GeneratedFile;

/// Options for `veyrheim make:voter`.
#[derive(Debug, Clone)]
pub struct MakeVoterOptions {
    /// Voter struct name in `PascalCase` (e.g. `BookOwnerVoter`).
    pub name: String,
    /// Optional target resource short name (e.g. `Book`).
    pub resource: Option<String>,
    /// Security attribute checked by `supports` (e.g. `BOOK_EDIT`).
    pub attribute: String,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Skip automatic `src/lib.rs` wiring.
    pub no_wire: bool,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeVoterOptions`] interactively with resource autocomplete and a smart
/// `<RESOURCE>_EDIT` default attribute.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_voter_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    name: Option<String>,
    resource: Option<String>,
    attribute: Option<String>,
    dir: PathBuf,
    no_wire: bool,
    force: bool,
) -> Result<MakeVoterOptions> {
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid voter identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Voter name (PascalCase, e.g. BookOwnerVoter)")
                .placeholder("BookOwnerVoter")
                .validator(&validator),
        )?
    };

    let resolved_resource = match resource {
        Some(r) => {
            let trimmed = r.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(to_pascal_case(trimmed))
            }
        }
        None if prompter.is_interactive() => {
            let suggestions = index.resource_names();
            let raw = prompter.text_with_options(
                TextPrompt::new("Target resource (blank for all resources)")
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

    let default_attr = resolved_resource.as_deref().map_or_else(
        || {
            format!(
                "{}_ACCESS",
                to_snake_case(&resolved_name).to_ascii_uppercase()
            )
        },
        |res| format!("{}_EDIT", to_snake_case(res).to_ascii_uppercase()),
    );

    let resolved_attribute = match attribute {
        Some(attr) => attr,
        None if prompter.is_interactive() => prompter.text_with_options(
            TextPrompt::new("Security attribute checked by `is_granted(...)`")
                .default(&default_attr)
                .suggestions(&index.security_attributes),
        )?,
        None => default_attr,
    };

    Ok(MakeVoterOptions {
        name: resolved_name,
        resource: resolved_resource,
        attribute: resolved_attribute,
        dir,
        no_wire,
        force,
    })
}

/// Renders the `veyrheim::SecurityVoter` source file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_voter_files(opts: &MakeVoterOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid voter name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let attr = &opts.attribute;

    let supports_body = if let Some(res) = &opts.resource {
        let res_pascal = to_pascal_case(res);
        format!("attribute == \"{attr}\" && resource_type == \"{res_pascal}\"")
    } else {
        format!("attribute == \"{attr}\"")
    };

    let contents = format!(
        r#"//! Security voter [`{pascal}`] for `{attr}`.

use std::any::Any;
use std::future::Future;

use veyrheim::{{Principal, SecurityVoter, Vote}};

/// Evaluates `is_granted('{attr}')` authorization decisions.
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl SecurityVoter for {pascal} {{
    fn supports(&self, attribute: &str, resource_type: &'static str) -> bool {{
        let _ = resource_type;
        {supports_body}
    }}

    fn vote(
        &self,
        _attribute: &str,
        _subject: Option<&(dyn Any + Send + Sync)>,
        _previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> impl Future<Output = Vote> + Send {{
        let decision = match user {{
            Some(principal) if principal.has_role("ROLE_ADMIN") => Vote::Granted,
            Some(_) => Vote::Denied,
            None => Vote::Denied,
        }};
        std::future::ready(decision)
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
    use crate::console::Console;
    use crate::makers::plan_from_generated;
    use crate::prompt::NonInteractivePrompter;
    use crate::wiring::WireItem;

    use super::*;

    #[test]
    fn generates_and_wires_voter() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim-voter-test-{}-{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lib_rs = dir.join("lib.rs");
        std::fs::write(
            &lib_rs,
            "use veyrheim::App;\npub fn build_app() { let _ = App::new()\n        .build(); }\n",
        )
        .unwrap();

        let opts = MakeVoterOptions {
            name: "BookOwnerVoter".to_owned(),
            resource: Some("Book".to_owned()),
            attribute: "BOOK_EDIT".to_owned(),
            dir: dir.clone(),
            no_wire: false,
            force: false,
        };
        let files = generate_voter_files(&opts).unwrap();
        let wire_item = WireItem::Voter {
            mod_name: "book_owner_voter".to_owned(),
            struct_name: "BookOwnerVoter".to_owned(),
        };
        let plan = plan_from_generated(
            "Create voter `BookOwnerVoter`",
            &opts.dir,
            &files,
            Some((&opts.dir, &wire_item, opts.no_wire)),
            &[],
        )
        .unwrap();

        let mut prompter = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut prompter, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);
        assert!(dir.join("book_owner_voter.rs").is_file());

        let updated = std::fs::read_to_string(&lib_rs).unwrap();
        assert!(updated.contains("pub mod book_owner_voter;"));
        assert!(updated.contains(".voter(book_owner_voter::BookOwnerVoter)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

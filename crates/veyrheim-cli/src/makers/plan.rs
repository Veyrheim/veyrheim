//! Unified file edit planning, diff preview, interactive confirmation, and post-make chaining.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::console::Console;
use crate::output::Table;
use crate::prompt::{Prompter, SelectItem};
use crate::scaffold_resource::GeneratedFile;
use crate::wiring::{WireItem, apply_wiring_to_source};

/// A single file creation or in-place modification staged in a [`FileEditPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEdit {
    /// Creates a new file at `path` with `contents`.
    Create {
        /// Destination filesystem path.
        path: PathBuf,
        /// Full UTF-8 contents to write.
        contents: String,
    },
    /// Modifies an existing file at `path` from `before` to `after`.
    Modify {
        /// Destination filesystem path.
        path: PathBuf,
        /// Original file contents prior to modification.
        before: String,
        /// Updated file contents to write.
        after: String,
        /// Human-readable summary of applied changes.
        changes: Vec<String>,
    },
}

impl FileEdit {
    /// Returns the target path of this edit.
    pub fn path(&self) -> &Path {
        match self {
            Self::Create { path, .. } | Self::Modify { path, .. } => path.as_path(),
        }
    }
}

/// Ordered set of file creations and modifications ready for preview, confirmation, and apply.
#[derive(Debug, Clone, Default)]
pub struct FileEditPlan {
    /// Short heading describing the planned operation (e.g. `Create resource Book`).
    pub title: String,
    /// Staged file edits in execution order.
    pub edits: Vec<FileEdit>,
    /// Follow-up hints shown after the plan is applied.
    pub next_steps: Vec<String>,
}

/// Outcome returned by [`FileEditPlan::confirm_and_apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// `true` if the edits were written to disk; `false` if aborted or empty.
    pub applied: bool,
    /// Paths of newly created files.
    pub created: Vec<PathBuf>,
    /// Paths of modified files.
    pub modified: Vec<PathBuf>,
    /// Formatted console summary suitable for printing to stdout.
    pub summary: String,
}

impl FileEditPlan {
    /// Creates an empty plan with the given heading `title`.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            edits: Vec::new(),
            next_steps: Vec::new(),
        }
    }

    /// Stages a new file creation.
    pub fn add_create(&mut self, path: PathBuf, contents: String) {
        self.edits.push(FileEdit::Create { path, contents });
    }

    /// Stages an in-place modification to an existing file.
    pub fn add_modify(
        &mut self,
        path: PathBuf,
        before: String,
        after: String,
        changes: Vec<String>,
    ) {
        self.edits.push(FileEdit::Modify {
            path,
            before,
            after,
            changes,
        });
    }

    /// Stages every [`GeneratedFile`] rooted at `base_dir` as a [`FileEdit::Create`].
    pub fn add_generated_files(&mut self, base_dir: &Path, files: &[GeneratedFile]) {
        for file in files {
            self.add_create(base_dir.join(&file.relative_path), file.contents.clone());
        }
    }

    /// Pre-computes `src/lib.rs` wiring for `item` as a staged [`FileEdit::Modify`] when
    /// `!no_wire` and `<src_dir>/lib.rs` exists.
    ///
    /// Returns any manual follow-up hints emitted by the wiring engine.
    ///
    /// # Errors
    ///
    /// Returns an error if `<src_dir>/lib.rs` exists but cannot be read.
    pub fn add_wire_item(
        &mut self,
        src_dir: &Path,
        item: &WireItem,
        no_wire: bool,
    ) -> Result<Vec<String>> {
        if no_wire {
            return Ok(Vec::new());
        }
        let lib_rs = src_dir.join("lib.rs");
        if !lib_rs.exists() {
            return Ok(Vec::new());
        }
        let before = fs::read_to_string(&lib_rs)
            .with_context(|| format!("failed to read `{}`", lib_rs.display()))?;
        let (after, changes, manual_hints) = apply_wiring_to_source(&before, item);
        if after != before {
            self.add_modify(lib_rs, before, after, changes);
        }
        Ok(manual_hints)
    }

    /// Appends a follow-up step displayed after the plan is applied.
    pub fn add_next_step(&mut self, step: impl Into<String>) {
        self.next_steps.push(step.into());
    }

    /// Returns `true` when no file edits are staged.
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// Renders a styled summary table of all staged actions plus unified diffs for every
    /// [`FileEdit::Modify`].
    pub fn render_preview(&self, console: &Console) -> String {
        let mut out = String::new();
        if !self.title.is_empty() {
            out.push_str(&console.render_section(&self.title));
        }

        if self.edits.is_empty() {
            out.push_str(&console.render_note("No file changes planned."));
            return out;
        }

        let theme = console.theme();
        let mut table = Table::new(["Action", "Path", "Details"]);
        for edit in &self.edits {
            match edit {
                FileEdit::Create { path, contents } => {
                    let lines = contents.lines().count();
                    table.add_row([
                        theme.status_badge("CREATE"),
                        theme.path(&path.display().to_string()),
                        format!("{lines} line(s)"),
                    ]);
                }
                FileEdit::Modify { path, changes, .. } => {
                    let details = if changes.is_empty() {
                        "modified".to_owned()
                    } else {
                        changes.join(", ")
                    };
                    table.add_row([
                        theme.status_badge("MODIFY"),
                        theme.path(&path.display().to_string()),
                        details,
                    ]);
                }
            }
        }
        out.push_str(&table.render_styled(theme));

        for edit in &self.edits {
            if let FileEdit::Modify {
                path,
                before,
                after,
                ..
            } = edit
            {
                out.push('\n');
                out.push_str(&console.render_diff(&path.display().to_string(), before, after));
            }
        }

        out
    }

    /// Validates overwrite safety, optionally displays the preview and asks for confirmation,
    /// writes all staged edits to disk, and returns an [`ApplyOutcome`].
    ///
    /// # Errors
    ///
    /// Returns an error if a [`FileEdit::Create`] target already exists when `!force`, if the
    /// interactive confirmation prompt fails, or if any directory/file write fails.
    pub fn confirm_and_apply(
        &self,
        prompter: &mut dyn Prompter,
        console: &Console,
        force: bool,
        auto_yes: bool,
    ) -> Result<ApplyOutcome> {
        if !force {
            for edit in &self.edits {
                if let FileEdit::Create { path, .. } = edit
                    && path.exists()
                {
                    bail!(
                        "refusing to overwrite existing file `{}` (pass --force to overwrite)",
                        path.display()
                    );
                }
            }
        }

        if self.is_empty() {
            return Ok(ApplyOutcome {
                applied: false,
                created: Vec::new(),
                modified: Vec::new(),
                summary: console.render_note("No file changes required."),
            });
        }

        if prompter.is_interactive() && !auto_yes {
            prompter.print_block(&self.render_preview(console));
            let confirmed =
                prompter.confirm(&format!("Apply {} file change(s)?", self.edits.len()), true)?;
            if !confirmed {
                return Ok(ApplyOutcome {
                    applied: false,
                    created: Vec::new(),
                    modified: Vec::new(),
                    summary: console.render_warning("Aborted; no files were modified."),
                });
            }
        }

        let mut created = Vec::new();
        let mut modified = Vec::new();

        for edit in &self.edits {
            match edit {
                FileEdit::Create { path, contents } => {
                    if let Some(parent) = path.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        fs::create_dir_all(parent)
                            .with_context(|| format!("create directory `{}`", parent.display()))?;
                    }
                    fs::write(path, contents)
                        .with_context(|| format!("write generated file `{}`", path.display()))?;
                    created.push(path.clone());
                }
                FileEdit::Modify { path, after, .. } => {
                    if let Some(parent) = path.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        fs::create_dir_all(parent)
                            .with_context(|| format!("create directory `{}`", parent.display()))?;
                    }
                    fs::write(path, after)
                        .with_context(|| format!("write modified file `{}`", path.display()))?;
                    modified.push(path.clone());
                }
            }
        }

        let summary = self.render_summary(*console, &created, &modified);
        Ok(ApplyOutcome {
            applied: true,
            created,
            modified,
            summary,
        })
    }

    fn render_summary(
        &self,
        console: Console,
        created: &[PathBuf],
        modified: &[PathBuf],
    ) -> String {
        let theme = console.theme();
        let heading = if self.title.is_empty() {
            "Changes applied"
        } else {
            self.title.as_str()
        };
        let mut out = console.render_success(heading);

        for path in created {
            let _ = writeln!(
                out,
                "  {} {}",
                theme.status_badge("CREATE"),
                theme.path(&path.display().to_string())
            );
        }
        for path in modified {
            let _ = writeln!(
                out,
                "  {} {}",
                theme.status_badge("MODIFY"),
                theme.path(&path.display().to_string())
            );
        }

        if !self.next_steps.is_empty() {
            out.push('\n');
            out.push_str(&console.render_section("Next steps"));
            for step in &self.next_steps {
                let _ = writeln!(out, "  {} {step}", theme.accent("▸"));
            }
        }

        out
    }
}

/// Optional follow-up action offered after a maker command completes interactively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpAction {
    /// Exit the wizard without running another command.
    Done,
    /// Run `veyrheim migrations:diff` to generate a schema migration from entities.
    RunMigrationsDiff,
    /// Run `veyrheim make:migration` with a suggested migration name.
    MakeMigration {
        /// Suggested `snake_case` migration name.
        suggested_name: String,
    },
    /// Run `veyrheim make:test` for the given resource.
    MakeTest {
        /// Resource short name in `PascalCase`.
        resource: String,
    },
    /// Run `veyrheim make:seeder` for the given entity/resource name.
    MakeSeeder {
        /// Seeder name in `PascalCase`.
        name: String,
    },
}

impl FollowUpAction {
    /// Converts this action into a descriptive [`SelectItem`] for interactive prompts.
    pub fn to_select_item(&self) -> SelectItem {
        match self {
            Self::Done => SelectItem::labeled(
                "done",
                "Done",
                Some("Return to shell without running another command".to_owned()),
            ),
            Self::RunMigrationsDiff => SelectItem::labeled(
                "migrations:diff",
                "migrations:diff",
                Some("Generate a SQL migration by diffing entities against the DB".to_owned()),
            ),
            Self::MakeMigration { suggested_name } => SelectItem::labeled(
                "make:migration",
                format!("make:migration {suggested_name}"),
                Some("Scaffold a blank SQL migration file".to_owned()),
            ),
            Self::MakeTest { resource } => SelectItem::labeled(
                "make:test",
                format!("make:test {resource}"),
                Some("Generate an end-to-end HTTP integration test suite".to_owned()),
            ),
            Self::MakeSeeder { name } => SelectItem::labeled(
                "make:seeder",
                format!("make:seeder {name}"),
                Some("Generate a database seeder script".to_owned()),
            ),
        }
    }
}

/// Prompts the user for an optional follow-up action after a maker succeeds.
///
/// Always places [`FollowUpAction::Done`] at index 0 as the default so pressing `<Enter>` exits
/// cleanly. Returns [`FollowUpAction::Done`] immediately in non-interactive mode.
///
/// # Errors
///
/// Returns an error if the interactive selection prompt fails or is cancelled.
pub fn prompt_follow_up(
    prompter: &mut dyn Prompter,
    actions: &[FollowUpAction],
) -> Result<FollowUpAction> {
    if !prompter.is_interactive() || actions.is_empty() {
        return Ok(FollowUpAction::Done);
    }

    let mut ordered = vec![FollowUpAction::Done];
    for action in actions {
        if *action != FollowUpAction::Done && !ordered.contains(action) {
            ordered.push(action.clone());
        }
    }

    let items: Vec<SelectItem> = ordered.iter().map(FollowUpAction::to_select_item).collect();
    let idx = prompter.select_items("Next step (press <Enter> to finish)", &items, 0)?;
    Ok(ordered.into_iter().nth(idx).unwrap_or(FollowUpAction::Done))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::prompt::{IoPrompter, NonInteractivePrompter};
    use crate::theme::Theme;

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_plan_{label}_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn renders_preview_plain_and_colored_with_diffs() {
        let mut plan = FileEditPlan::new("Create Book resource");
        plan.add_create(
            PathBuf::from("src/book/mod.rs"),
            "pub struct Book;\n".to_owned(),
        );
        plan.add_modify(
            PathBuf::from("src/lib.rs"),
            "pub mod author;\n".to_owned(),
            "pub mod author;\npub mod book;\n".to_owned(),
            vec!["added `pub mod book;`".to_owned()],
        );

        let plain_preview = plan.render_preview(&Console::plain());
        assert!(plain_preview.contains("Create Book resource"));
        assert!(plain_preview.contains("CREATE"));
        assert!(plain_preview.contains("MODIFY"));
        assert!(plain_preview.contains("src/book/mod.rs"));
        assert!(plain_preview.contains("+pub mod book;"));
        assert!(!plain_preview.contains('\x1b'));

        let colored = plan.render_preview(&Console::new(Theme::colored(), false));
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("+pub mod book;"));
    }

    #[test]
    fn refuses_overwrite_without_force_and_honors_user_decline() {
        let root = temp_dir("guard");
        let existing = root.join("existing.rs");
        fs::write(&existing, "// original\n").unwrap();

        let mut plan = FileEditPlan::new("Write file");
        plan.add_create(existing.clone(), "// new\n".to_owned());

        let mut non_int = NonInteractivePrompter;
        assert!(
            plan.confirm_and_apply(&mut non_int, &Console::plain(), false, true)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&existing).unwrap(), "// original\n");

        // User declines in interactive mode even with force = true.
        let mut output = Vec::new();
        let mut decline_prompter = IoPrompter::new(Cursor::new("n\n"), &mut output, true);
        let outcome = plan
            .confirm_and_apply(&mut decline_prompter, &Console::plain(), true, false)
            .unwrap();
        assert!(!outcome.applied);
        assert_eq!(outcome.created, Vec::<PathBuf>::new());
        assert!(outcome.summary.contains("Aborted"));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "// original\n");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn applies_creates_and_modifies_and_reports_summary() {
        let root = temp_dir("apply");
        let lib_rs = root.join("src/lib.rs");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            &lib_rs,
            "use veyrheim::App;\npub fn build_app() { let _ = App::new()\n    .build(); }\n",
        )
        .unwrap();

        let mut plan = FileEditPlan::new("Create Book");
        plan.add_create(
            root.join("src/book/mod.rs"),
            "pub struct Book;\n".to_owned(),
        );
        let hints = plan
            .add_wire_item(
                &root.join("src"),
                &WireItem::Resource {
                    mod_name: "book".to_owned(),
                    struct_name: "Book".to_owned(),
                    store_type: None,
                },
                false,
            )
            .unwrap();
        assert_eq!(hints, Vec::<String>::new());
        plan.add_next_step("Run `cargo test`");

        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(Cursor::new("y\n"), &mut output, true);
        let outcome = plan
            .confirm_and_apply(&mut prompter, &Console::plain(), false, false)
            .unwrap();

        assert!(outcome.applied);
        assert_eq!(outcome.created.len(), 1);
        assert_eq!(outcome.modified.len(), 1);
        assert!(outcome.summary.contains("✓ Create Book"));
        assert!(outcome.summary.contains("Run `cargo test`"));
        assert!(root.join("src/book/mod.rs").exists());
        assert!(
            fs::read_to_string(&lib_rs)
                .unwrap()
                .contains("pub mod book;")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prompts_follow_up_actions_with_done_default() {
        let actions = [
            FollowUpAction::RunMigrationsDiff,
            FollowUpAction::MakeTest {
                resource: "Book".to_owned(),
            },
        ];

        let mut non_int = NonInteractivePrompter;
        assert_eq!(
            prompt_follow_up(&mut non_int, &actions).unwrap(),
            FollowUpAction::Done
        );

        let mut out = Vec::new();
        let mut enter = IoPrompter::new(Cursor::new("\n"), &mut out, true);
        assert_eq!(
            prompt_follow_up(&mut enter, &actions).unwrap(),
            FollowUpAction::Done
        );

        let mut out2 = Vec::new();
        let mut pick_test = IoPrompter::new(Cursor::new("3\n"), &mut out2, true);
        assert_eq!(
            prompt_follow_up(&mut pick_test, &actions).unwrap(),
            FollowUpAction::MakeTest {
                resource: "Book".to_owned()
            }
        );
    }
}

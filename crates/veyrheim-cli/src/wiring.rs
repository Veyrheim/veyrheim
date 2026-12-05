//! Pure, idempotent `src/lib.rs` auto-wiring engine for generated modules, resources, voters,
//! lifecycle hooks, and authenticators.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Item to wire into a Veyrheim project's `src/lib.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireItem {
    /// Declares `pub mod <mod_name>;`.
    Module {
        /// Rust module identifier.
        mod_name: String,
    },
    /// Declares `pub mod`, imports the resource struct, and registers `.resource::<T>()`
    /// (plus optional `.state(<store_type>::default())`) on `App::new()`.
    Resource {
        /// Rust module identifier.
        mod_name: String,
        /// Resource struct name.
        struct_name: String,
        /// Optional in-memory store type to register via `.state(...)`.
        store_type: Option<String>,
    },
    /// Declares `pub mod` and registers `.voter(<mod_name>::<struct_name>)`.
    Voter {
        /// Rust module identifier.
        mod_name: String,
        /// Voter struct name.
        struct_name: String,
    },
    /// Declares `pub mod` and registers `.hook(<mod_name>::<struct_name>)`.
    Hook {
        /// Rust module identifier.
        mod_name: String,
        /// Hook struct name.
        struct_name: String,
    },
    /// Declares `pub mod` and registers `.authenticator(<mod_name>::<struct_name>)`.
    Authenticator {
        /// Rust module identifier.
        mod_name: String,
        /// Authenticator struct name.
        struct_name: String,
    },
}

/// Summary of changes applied (or manual hints required) when wiring into `src/lib.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireReport {
    /// Path to the target file.
    pub file: PathBuf,
    /// `true` if the file contents were modified.
    pub modified: bool,
    /// Human-readable list of applied edits.
    pub changes: Vec<String>,
    /// Manual follow-up instructions when automatic builder wiring could not be located.
    pub manual_hints: Vec<String>,
}

/// Applies wiring for `item` to `source`, returning `(updated_source, changes, manual_hints)`.
pub fn apply_wiring_to_source(source: &str, item: &WireItem) -> (String, Vec<String>, Vec<String>) {
    let mut updated = source.to_owned();
    let mut changes = Vec::new();
    let mut manual_hints = Vec::new();

    let mod_name = match item {
        WireItem::Module { mod_name }
        | WireItem::Resource { mod_name, .. }
        | WireItem::Voter { mod_name, .. }
        | WireItem::Hook { mod_name, .. }
        | WireItem::Authenticator { mod_name, .. } => mod_name.as_str(),
    };

    let mod_decl = format!("pub mod {mod_name};");
    if !contains_line(&updated, &mod_decl) {
        updated = insert_pub_mod(&updated, &mod_decl);
        changes.push(format!("added `{mod_decl}`"));
    }

    match item {
        WireItem::Module { .. } => {}
        WireItem::Resource {
            mod_name,
            struct_name,
            store_type,
        } => {
            let use_line = format!("use crate::{mod_name}::{struct_name};");
            if !contains_line(&updated, &use_line) {
                updated = insert_use_line(&updated, &use_line);
                changes.push(format!("added `{use_line}`"));
            }

            let mut builder_calls = Vec::new();
            if let Some(store) = store_type {
                builder_calls.push(format!(".state({store}::default())"));
            }
            builder_calls.push(format!(".resource::<{struct_name}>()"));

            insert_builder_calls(
                &mut updated,
                &builder_calls,
                &mut changes,
                &mut manual_hints,
            );
        }
        WireItem::Voter {
            mod_name,
            struct_name,
        } => {
            let call = format!(".voter({mod_name}::{struct_name})");
            insert_builder_calls(&mut updated, &[call], &mut changes, &mut manual_hints);
        }
        WireItem::Hook {
            mod_name,
            struct_name,
        } => {
            let call = format!(".hook({mod_name}::{struct_name})");
            insert_builder_calls(&mut updated, &[call], &mut changes, &mut manual_hints);
        }
        WireItem::Authenticator {
            mod_name,
            struct_name,
        } => {
            let call = format!(".authenticator({mod_name}::{struct_name})");
            insert_builder_calls(&mut updated, &[call], &mut changes, &mut manual_hints);
        }
    }

    (updated, changes, manual_hints)
}

/// Reads `lib_rs`, applies wiring for `item`, and writes the updated file if modified.
///
/// # Errors
///
/// Returns an error if `lib_rs` cannot be read or written.
pub fn wire_into_lib_rs(lib_rs: &Path, item: &WireItem) -> Result<WireReport> {
    let original = fs::read_to_string(lib_rs)
        .with_context(|| format!("failed to read `{}`", lib_rs.display()))?;
    let (updated, changes, manual_hints) = apply_wiring_to_source(&original, item);
    let modified = updated != original;
    if modified {
        fs::write(lib_rs, updated)
            .with_context(|| format!("failed to write `{}`", lib_rs.display()))?;
    }
    Ok(WireReport {
        file: lib_rs.to_path_buf(),
        modified,
        changes,
        manual_hints,
    })
}

fn contains_line(source: &str, target: &str) -> bool {
    source.lines().any(|line| line.trim() == target)
}

fn insert_pub_mod(source: &str, mod_decl: &str) -> String {
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    if let Some(last_mod_idx) = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("pub mod "))
    {
        lines.insert(last_mod_idx + 1, mod_decl.to_owned());
        return join_lines(&lines, source.ends_with('\n'));
    }

    // Insert after leading inner doc comments (`//!`) and blank lines.
    let mut insert_idx = 0;
    while insert_idx < lines.len()
        && (lines[insert_idx].trim_start().starts_with("//!")
            || lines[insert_idx].trim().is_empty())
    {
        insert_idx += 1;
    }
    lines.insert(insert_idx, mod_decl.to_owned());
    join_lines(&lines, source.ends_with('\n'))
}

fn insert_use_line(source: &str, use_line: &str) -> String {
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    if let Some(last_use_idx) = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("use "))
    {
        lines.insert(last_use_idx + 1, use_line.to_owned());
        return join_lines(&lines, source.ends_with('\n'));
    }

    if let Some(last_mod_idx) = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("pub mod "))
    {
        lines.insert(last_mod_idx + 1, String::new());
        lines.insert(last_mod_idx + 2, use_line.to_owned());
        return join_lines(&lines, source.ends_with('\n'));
    }

    lines.insert(0, use_line.to_owned());
    join_lines(&lines, source.ends_with('\n'))
}

fn insert_builder_calls(
    source: &mut String,
    calls: &[String],
    changes: &mut Vec<String>,
    manual_hints: &mut Vec<String>,
) {
    let has_app_new = source.contains("App::new(");
    let mut lines: Vec<String> = source.lines().map(ToOwned::to_owned).collect();

    let build_idx = if has_app_new {
        lines
            .iter()
            .position(|l| l.trim_start().starts_with(".build()"))
    } else {
        None
    };

    let Some(idx) = build_idx else {
        for call in calls {
            if !source.contains(call.as_str()) {
                manual_hints.push(format!("Register `{call}` on your `App::new()` builder."));
            }
        }
        return;
    };

    let indent: String = lines[idx]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();

    let mut insert_at = idx;
    for call in calls {
        if source.contains(call.as_str()) {
            continue;
        }
        lines.insert(insert_at, format!("{indent}{call}"));
        insert_at += 1;
        changes.push(format!("added `{call}`"));
    }

    *source = join_lines(&lines, source.ends_with('\n'));
}

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    let mut out = lines.join("\n");
    if trailing_newline || !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_LIB: &str = r#"//! Demo API.

pub mod book;

use veyrheim::App;

pub fn build_app() -> veyrheim::BuiltApp {
    App::new()
        .title("Demo")
        .build()
        .expect("build app")
}
"#;

    #[test]
    fn wires_resource_voter_hook_and_authenticator_idempotently() {
        let resource = WireItem::Resource {
            mod_name: "author".to_owned(),
            struct_name: "Author".to_owned(),
            store_type: Some("author::AuthorStore".to_owned()),
        };
        let (after_res, changes, hints) = apply_wiring_to_source(SAMPLE_LIB, &resource);
        assert_eq!(hints, Vec::<String>::new());
        assert_eq!(changes.len(), 4);
        assert!(after_res.contains("pub mod author;"));
        assert!(after_res.contains("use crate::author::Author;"));
        assert!(after_res.contains("        .state(author::AuthorStore::default())\n"));
        assert!(after_res.contains("        .resource::<Author>()\n        .build()"));

        // Running again is a no-op.
        let (again, changes2, hints2) = apply_wiring_to_source(&after_res, &resource);
        assert_eq!(again, after_res);
        assert_eq!(changes2, Vec::<String>::new());
        assert_eq!(hints2, Vec::<String>::new());

        let voter = WireItem::Voter {
            mod_name: "security".to_owned(),
            struct_name: "BookVoter".to_owned(),
        };
        let (after_voter, _, _) = apply_wiring_to_source(&after_res, &voter);
        assert!(after_voter.contains("pub mod security;"));
        assert!(after_voter.contains("        .voter(security::BookVoter)\n"));

        let hook = WireItem::Hook {
            mod_name: "audit".to_owned(),
            struct_name: "AuditHook".to_owned(),
        };
        let (after_hook, _, _) = apply_wiring_to_source(&after_voter, &hook);
        assert!(after_hook.contains("        .hook(audit::AuditHook)\n"));

        let auth = WireItem::Authenticator {
            mod_name: "auth".to_owned(),
            struct_name: "BearerAuth".to_owned(),
        };
        let (after_auth, _, _) = apply_wiring_to_source(&after_hook, &auth);
        assert!(after_auth.contains("        .authenticator(auth::BearerAuth)\n"));
    }

    #[test]
    fn emits_manual_hints_when_builder_is_absent() {
        let minimal = "//! Minimal lib.\n";
        let item = WireItem::Voter {
            mod_name: "security".to_owned(),
            struct_name: "AdminVoter".to_owned(),
        };
        let (updated, changes, hints) = apply_wiring_to_source(minimal, &item);
        assert!(updated.contains("pub mod security;"));
        assert_eq!(changes.len(), 1);
        assert_eq!(hints.len(), 1);
        assert!(hints[0].contains(".voter(security::AdminVoter)"));
    }
}

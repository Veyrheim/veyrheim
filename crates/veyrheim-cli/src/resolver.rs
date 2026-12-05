//! Canonical command registry, Symfony Console-style abbreviation resolution, fuzzy typo
//! suggestions, argv rewriting, and interactive command launcher.

use anyhow::{Result, bail};

use crate::console::Console;
use crate::project_index::ProjectIndex;
use crate::prompt::{PromptCancelled, Prompter, SelectItem};
use crate::theme::Theme;

/// Canonical metadata for a single `veyrheim` CLI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    /// Canonical command name (for example `"make:resource"` or `"route:list"`).
    pub name: &'static str,
    /// Display group heading used by `veyrheim list` and the interactive command launcher.
    pub group: &'static str,
    /// Concise single-line description shown in listings and pickers.
    pub description: &'static str,
    /// Visible aliases accepted as exact matches alongside [`Self::name`].
    pub aliases: &'static [&'static str],
}

/// Ordered group headings for `veyrheim list`.
const LIST_GROUP_ORDER: &[&str] = &[
    "General",
    "Lifecycle",
    "Inspection & Debug",
    "Make (Code Generation)",
    "Database",
    "Migrations",
    "Codegen",
];

/// Group ordering and short tags for the interactive command palette (daily DX priority).
const PALETTE_GROUP_ORDER: &[(&str, &str)] = &[
    ("Make (Code Generation)", "make"),
    ("Inspection & Debug", "inspect"),
    ("Lifecycle", "lifecycle"),
    ("Migrations", "migrations"),
    ("Database", "database"),
    ("General", "general"),
    ("Codegen", "codegen"),
];

/// Single source of truth for all 41 `veyrheim` CLI commands across all 7 command groups.
pub const COMMAND_SPECS: &[CommandSpec] = &[
    // General (4)
    CommandSpec {
        name: "list",
        group: "General",
        description: "List all available commands",
        aliases: &[],
    },
    CommandSpec {
        name: "about",
        group: "General",
        description: "Display application, project, and toolchain summary",
        aliases: &[],
    },
    CommandSpec {
        name: "doctor",
        group: "General",
        description: "Run diagnostic checks on toolchain, app, and database",
        aliases: &["check"],
    },
    CommandSpec {
        name: "completions",
        group: "General",
        description: "Generate shell completion scripts",
        aliases: &["completion"],
    },
    // Lifecycle (4)
    CommandSpec {
        name: "new",
        group: "Lifecycle",
        description: "Scaffold a new Veyrheim project",
        aliases: &[],
    },
    CommandSpec {
        name: "serve",
        group: "Lifecycle",
        description: "Run the development server with hot reload",
        aliases: &["dev"],
    },
    CommandSpec {
        name: "build",
        group: "Lifecycle",
        description: "Build the application binary",
        aliases: &[],
    },
    CommandSpec {
        name: "start",
        group: "Lifecycle",
        description: "Run the compiled production binary",
        aliases: &[],
    },
    // Inspection & Debug (8)
    CommandSpec {
        name: "route:list",
        group: "Inspection & Debug",
        description: "List all mounted HTTP routes",
        aliases: &["route-list", "debug:router", "debug-router"],
    },
    CommandSpec {
        name: "route:match",
        group: "Inspection & Debug",
        description: "Match an HTTP method and path against routes",
        aliases: &["route-match", "router:match", "router-match"],
    },
    CommandSpec {
        name: "debug:resource",
        group: "Inspection & Debug",
        description: "Inspect registered API resources",
        aliases: &["debug-resource"],
    },
    CommandSpec {
        name: "debug:security",
        group: "Inspection & Debug",
        description: "Inspect authenticator, voters, and security rules",
        aliases: &["debug-security"],
    },
    CommandSpec {
        name: "debug:state",
        group: "Inspection & Debug",
        description: "Inspect container state, hooks, and handler bindings",
        aliases: &["debug-state", "debug:container", "debug-container"],
    },
    CommandSpec {
        name: "openapi:export",
        group: "Inspection & Debug",
        description: "Export the OpenAPI 3.1 JSON specification",
        aliases: &["openapi-export", "api:openapi:export"],
    },
    CommandSpec {
        name: "hydra:export",
        group: "Inspection & Debug",
        description: "Export the Hydra ApiDocumentation JSON-LD document",
        aliases: &["hydra-export", "api:hydra:export"],
    },
    CommandSpec {
        name: "cache:purge",
        group: "Inspection & Debug",
        description: "Purge HTTP cache entries by IRI",
        aliases: &["cache-purge", "cache:clear", "cache-clear"],
    },
    // Make (Code Generation) (13)
    CommandSpec {
        name: "make:resource",
        group: "Make (Code Generation)",
        description: "Generate a resource contract, provider, and processor",
        aliases: &["make-resource"],
    },
    CommandSpec {
        name: "make:entity",
        group: "Make (Code Generation)",
        description: "Generate a SeaORM entity",
        aliases: &["make-entity"],
    },
    CommandSpec {
        name: "make:mapper",
        group: "Make (Code Generation)",
        description: "Generate entity-to-resource and filterable column mappers",
        aliases: &["make-mapper"],
    },
    CommandSpec {
        name: "make:provider",
        group: "Make (Code Generation)",
        description: "Generate a state provider skeleton",
        aliases: &["make-provider"],
    },
    CommandSpec {
        name: "make:processor",
        group: "Make (Code Generation)",
        description: "Generate a state processor skeleton",
        aliases: &["make-processor"],
    },
    CommandSpec {
        name: "make:dto",
        group: "Make (Code Generation)",
        description: "Generate a request or response DTO",
        aliases: &["make-dto"],
    },
    CommandSpec {
        name: "make:voter",
        group: "Make (Code Generation)",
        description: "Generate a SecurityVoter skeleton",
        aliases: &["make-voter"],
    },
    CommandSpec {
        name: "make:authenticator",
        group: "Make (Code Generation)",
        description: "Generate an Authenticator skeleton",
        aliases: &["make-authenticator"],
    },
    CommandSpec {
        name: "make:hook",
        group: "Make (Code Generation)",
        description: "Generate a LifecycleHook skeleton",
        aliases: &["make-hook"],
    },
    CommandSpec {
        name: "make:filter",
        group: "Make (Code Generation)",
        description: "Generate a custom Filter skeleton",
        aliases: &["make-filter"],
    },
    CommandSpec {
        name: "make:test",
        group: "Make (Code Generation)",
        description: "Generate an integration test skeleton",
        aliases: &["make-test"],
    },
    CommandSpec {
        name: "make:seeder",
        group: "Make (Code Generation)",
        description: "Generate a SQL or Rust database seeder",
        aliases: &["make-seeder"],
    },
    CommandSpec {
        name: "make:migration",
        group: "Make (Code Generation)",
        description: "Generate a new SQL migration file",
        aliases: &["make-migration"],
    },
    // Database (5)
    CommandSpec {
        name: "db:create",
        group: "Database",
        description: "Create the configured database",
        aliases: &["db-create"],
    },
    CommandSpec {
        name: "db:drop",
        group: "Database",
        description: "Drop the configured database",
        aliases: &["db-drop"],
    },
    CommandSpec {
        name: "db:query",
        group: "Database",
        description: "Execute an ad-hoc SQL query",
        aliases: &["db-query"],
    },
    CommandSpec {
        name: "db:seed",
        group: "Database",
        description: "Run database seeders",
        aliases: &["db-seed"],
    },
    CommandSpec {
        name: "db:schema:validate",
        group: "Database",
        description: "Validate database schema against SeaORM entities",
        aliases: &["db-schema-validate", "schema:validate"],
    },
    // Migrations (6)
    CommandSpec {
        name: "migrations:generate",
        group: "Migrations",
        description: "Generate a new SQL migration file",
        aliases: &["migrations-generate", "migration:generate"],
    },
    CommandSpec {
        name: "migrations:diff",
        group: "Migrations",
        description: "Generate a migration from SeaORM entity schema diff",
        aliases: &["migrations-diff", "migration:diff"],
    },
    CommandSpec {
        name: "migrations:migrate",
        group: "Migrations",
        description: "Apply pending database migrations",
        aliases: &["migrations-migrate", "migration:up"],
    },
    CommandSpec {
        name: "migrations:rollback",
        group: "Migrations",
        description: "Roll back applied database migrations",
        aliases: &["migrations-rollback", "migration:down"],
    },
    CommandSpec {
        name: "migrations:status",
        group: "Migrations",
        description: "Show applied and pending migrations",
        aliases: &["migrations-status", "migration:status"],
    },
    CommandSpec {
        name: "migrations:fresh",
        group: "Migrations",
        description: "Drop all tables and re-apply all migrations",
        aliases: &["migrations-fresh", "migration:fresh"],
    },
    // Codegen (1)
    CommandSpec {
        name: "generate:ts",
        group: "Codegen",
        description: "Generate TypeScript types and Hydra client from OpenAPI",
        aliases: &["generate-ts"],
    },
];

/// Returns all commands grouped in canonical display order for `veyrheim list`.
#[must_use]
pub fn grouped_commands() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    LIST_GROUP_ORDER
        .iter()
        .map(|&group| {
            let entries = COMMAND_SPECS
                .iter()
                .filter(|spec| spec.group == group)
                .map(|spec| (spec.name, spec.description))
                .collect();
            (group, entries)
        })
        .collect()
}

/// Outcome of resolving a user-supplied command token against [`COMMAND_SPECS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveOutcome {
    /// Exact match against a canonical command name or one of its visible aliases.
    Exact(&'static str),
    /// Unambiguous Symfony-style colon-segment or single-segment prefix abbreviation.
    Abbreviated {
        /// Original abbreviated token typed by the user.
        input: String,
        /// Resolved canonical command name.
        resolved: &'static str,
    },
    /// Prefix abbreviation matched two or more commands.
    Ambiguous {
        /// Original token typed by the user.
        input: String,
        /// Matching candidate commands in canonical order.
        candidates: Vec<&'static CommandSpec>,
    },
    /// No exact or prefix match, but up to three similar commands were found.
    DidYouMean {
        /// Original mistyped token.
        input: String,
        /// Ranked close command suggestions (at most 3).
        suggestions: Vec<&'static CommandSpec>,
    },
    /// Token did not match any known command closely enough.
    Unknown {
        /// Original unrecognized token.
        input: String,
    },
}

/// Resolves a raw CLI command token using exact matching, Symfony Console colon-segment prefix
/// abbreviations, and Levenshtein/subsequence similarity suggestions.
#[must_use]
pub fn resolve_command_name(input: &str) -> ResolveOutcome {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return ResolveOutcome::Unknown {
            input: input.to_owned(),
        };
    }

    // 1. Exact case-insensitive match against canonical name or visible aliases.
    for spec in COMMAND_SPECS {
        if spec.name.eq_ignore_ascii_case(trimmed)
            || spec.aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
        {
            return ResolveOutcome::Exact(spec.name);
        }
    }

    let lower = trimmed.to_ascii_lowercase();

    // 2. Colon-segment prefix matching (Symfony Console shorthand).
    let input_segments: Vec<&str> = lower.split(':').collect();
    if input_segments.iter().all(|seg| !seg.is_empty()) {
        let prefix_matches: Vec<&'static CommandSpec> = COMMAND_SPECS
            .iter()
            .filter(|spec| {
                let candidate_segments: Vec<&str> = spec.name.split(':').collect();
                candidate_segments.len() == input_segments.len()
                    && input_segments
                        .iter()
                        .zip(candidate_segments.iter())
                        .all(|(in_seg, cand_seg)| cand_seg.starts_with(in_seg))
            })
            .collect();

        match prefix_matches.len() {
            1 => {
                return ResolveOutcome::Abbreviated {
                    input: trimmed.to_owned(),
                    resolved: prefix_matches[0].name,
                };
            }
            n if n > 1 => {
                return ResolveOutcome::Ambiguous {
                    input: trimmed.to_owned(),
                    candidates: prefix_matches,
                };
            }
            _ => {}
        }
    }

    // 3. Fuzzy similarity (Levenshtein edit distance + substring/subsequence boost).
    let max_dist = (lower.chars().count() / 3).clamp(2, 4);
    let mut scored: Vec<(usize, usize, &'static CommandSpec)> = COMMAND_SPECS
        .iter()
        .filter_map(|spec| {
            let mut best: Option<(usize, usize)> = None;
            for candidate in std::iter::once(spec.name).chain(spec.aliases.iter().copied()) {
                let cand_lower = candidate.to_ascii_lowercase();
                let dist = levenshtein(&lower, &cand_lower);
                let is_substr = lower.len() >= 3 && cand_lower.contains(&lower);
                let is_subseq = lower.len() >= 3 && is_subsequence(&lower, &cand_lower);

                if dist <= max_dist || is_substr {
                    let score = if is_substr {
                        dist.saturating_sub(2)
                    } else if is_subseq {
                        dist.saturating_sub(1)
                    } else {
                        dist
                    };
                    let pair = (score, dist);
                    if best.is_none_or(|b| pair < b) {
                        best = Some(pair);
                    }
                }
            }
            best.map(|(score, dist)| (score, dist, spec))
        })
        .collect();

    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.name.cmp(b.2.name))
    });
    scored.truncate(3);

    if scored.is_empty() {
        ResolveOutcome::Unknown {
            input: trimmed.to_owned(),
        }
    } else {
        ResolveOutcome::DidYouMean {
            input: trimmed.to_owned(),
            suggestions: scored.into_iter().map(|(_, _, spec)| spec).collect(),
        }
    }
}

/// Rewrites the first positional command token in `args` when it is a Symfony-style abbreviation,
/// an ambiguous prefix, or a close typo.
///
/// Global flags (`-n`, `--no-interaction`, `--no-color`, `-y`, `--yes`, `--color <val>`,
/// `--color=<val>`) appearing before the command are skipped. Returns `args` unchanged when
/// `-h`, `--help`, `-V`, `--version`, `help`, or no command token is encountered.
///
/// # Errors
///
/// Returns an error if an ambiguous or mistyped command cannot be resolved in non-interactive
/// mode, or if the user cancels interactive disambiguation ([`PromptCancelled`]).
pub fn rewrite_argv(
    mut args: Vec<String>,
    prompter: &mut dyn Prompter,
    theme: Theme,
) -> Result<Vec<String>> {
    let Some(cmd_idx) = find_command_token_index(&args) else {
        return Ok(args);
    };

    let token = args[cmd_idx].clone();
    match resolve_command_name(&token) {
        ResolveOutcome::Exact(_) | ResolveOutcome::Unknown { .. } => Ok(args),
        ResolveOutcome::Abbreviated { input, resolved } => {
            resolved.clone_into(&mut args[cmd_idx]);
            if prompter.is_interactive() {
                prompter.print_note(&format!(
                    "{} -> {}",
                    theme.muted(&input),
                    theme.command(resolved)
                ));
            }
            Ok(args)
        }
        ResolveOutcome::Ambiguous { input, candidates } => {
            if prompter.is_interactive() {
                let items: Vec<SelectItem> = candidates
                    .iter()
                    .map(|spec| SelectItem::new(spec.name, spec.description))
                    .collect();
                let picked = prompter.select_items(
                    &format!("Command `{input}` is ambiguous. Select a command"),
                    &items,
                    0,
                )?;
                args[cmd_idx].clone_from(&items[picked].value);
                Ok(args)
            } else {
                let names: Vec<&str> = candidates.iter().map(|spec| spec.name).collect();
                bail!(
                    "command `{input}` is ambiguous; matching commands: {}",
                    names.join(", ")
                );
            }
        }
        ResolveOutcome::DidYouMean { input, suggestions } => {
            if prompter.is_interactive() {
                let mut items: Vec<SelectItem> = suggestions
                    .iter()
                    .map(|spec| SelectItem::new(spec.name, spec.description))
                    .collect();
                items.push(SelectItem::labeled(
                    "cancel",
                    "Cancel",
                    Some("Exit without running".to_owned()),
                ));
                let picked = prompter.select_items(
                    &format!("Command `{input}` is not defined. Did you mean"),
                    &items,
                    0,
                )?;
                if items[picked].value == "cancel" {
                    return Err(anyhow::Error::new(PromptCancelled));
                }
                args[cmd_idx].clone_from(&items[picked].value);
                Ok(args)
            } else {
                let names: Vec<&str> = suggestions.iter().map(|spec| spec.name).collect();
                bail!(
                    "command `{input}` is not defined. Did you mean: {}?",
                    names.join(", ")
                );
            }
        }
    }
}

fn find_command_token_index(args: &[String]) -> Option<usize> {
    let mut i = 1;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" | "-V" | "--version" | "help" => return None,
            "-n" | "--no-interaction" | "--no-color" | "-y" | "--yes" => {
                i += 1;
            }
            "--color" => {
                i += 2;
            }
            s if s.starts_with("--color=") => {
                i += 1;
            }
            s if s.starts_with('-') => return None,
            _ => return Some(i),
        }
    }
    None
}

/// Launches the interactive command palette for bare `veyrheim` invocations on a TTY.
///
/// Renders the Veyrheim CLI banner with a concise project summary and prompts the user to select
/// a command (or exit). Returns `Ok(None)` when `"exit"` is selected.
///
/// # Errors
///
/// Returns an error if the prompt fails or is cancelled ([`PromptCancelled`]).
pub fn prompt_command_palette(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    theme: Theme,
) -> Result<Option<String>> {
    let subtitle = format_project_subtitle(index);
    let banner = Console::new(theme, true).render_banner(Some(&subtitle));
    prompter.print_block(&banner);

    let mut items = Vec::with_capacity(COMMAND_SPECS.len() + 1);
    for &(group, tag) in PALETTE_GROUP_ORDER {
        for spec in COMMAND_SPECS.iter().filter(|s| s.group == group) {
            items.push(SelectItem::new(
                spec.name,
                format!("[{tag}] {}", spec.description),
            ));
        }
    }
    items.push(SelectItem::labeled(
        "exit",
        "Exit",
        Some("Close interactive launcher".to_owned()),
    ));

    let picked = prompter.select_items("Select a command (type to filter)", &items, 0)?;
    let chosen = &items[picked].value;
    if chosen == "exit" {
        Ok(None)
    } else {
        Ok(Some(chosen.clone()))
    }
}

fn format_project_subtitle(index: &ProjectIndex) -> String {
    let Some(pkg) = index.package_name.as_deref() else {
        if index.project_root.is_some() {
            let count = index.resources.len();
            let res_label = if count == 1 {
                "1 resource".to_owned()
            } else {
                format!("{count} resources")
            };
            return if index.has_orm {
                format!("Workspace project · {res_label} · ORM")
            } else {
                format!("Workspace project · {res_label}")
            };
        }
        return "No Cargo project in current directory".to_owned();
    };

    let count = index.resources.len();
    let res_label = if count == 1 {
        "1 resource".to_owned()
    } else {
        format!("{count} resources")
    };
    if index.has_orm {
        format!("Project: {pkg} · {res_label} · ORM")
    } else {
        format!("Project: {pkg} · {res_label}")
    }
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut needle_chars = needle.chars();
    let Some(mut target) = needle_chars.next() else {
        return true;
    };
    for ch in haystack.chars() {
        if ch == target {
            match needle_chars.next() {
                Some(next) => target = next,
                None => return true,
            }
        }
    }
    false
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.is_empty() {
        return b_chars.len();
    }
    if b_chars.is_empty() {
        return a_chars.len();
    }

    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];

    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[b_chars.len()]
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::prompt::{IoPrompter, NonInteractivePrompter};

    #[test]
    fn registry_contains_all_41_commands_across_7_groups() {
        assert_eq!(COMMAND_SPECS.len(), 41);
        let grouped = grouped_commands();
        assert_eq!(grouped.len(), 7);
        let total: usize = grouped.iter().map(|(_, cmds)| cmds.len()).sum();
        assert_eq!(total, 41);
    }

    #[test]
    fn resolves_exact_names_and_visible_aliases() {
        assert_eq!(
            resolve_command_name("make:resource"),
            ResolveOutcome::Exact("make:resource")
        );
        assert_eq!(
            resolve_command_name("MAKE:RESOURCE"),
            ResolveOutcome::Exact("make:resource")
        );
        assert_eq!(
            resolve_command_name("debug:router"),
            ResolveOutcome::Exact("route:list")
        );
        assert_eq!(resolve_command_name("dev"), ResolveOutcome::Exact("serve"));
        assert_eq!(
            resolve_command_name("check"),
            ResolveOutcome::Exact("doctor")
        );
        assert_eq!(
            resolve_command_name("schema:validate"),
            ResolveOutcome::Exact("db:schema:validate")
        );
    }

    #[test]
    fn resolves_symfony_abbreviations_and_detects_ambiguity() {
        // Colon-segment unambiguous abbreviations.
        assert_eq!(
            resolve_command_name("ma:r"),
            ResolveOutcome::Abbreviated {
                input: "ma:r".to_owned(),
                resolved: "make:resource",
            }
        );
        assert_eq!(
            resolve_command_name("r:l"),
            ResolveOutcome::Abbreviated {
                input: "r:l".to_owned(),
                resolved: "route:list",
            }
        );
        assert_eq!(
            resolve_command_name("d:r"),
            ResolveOutcome::Abbreviated {
                input: "d:r".to_owned(),
                resolved: "debug:resource",
            }
        );
        assert_eq!(
            resolve_command_name("db:s:v"),
            ResolveOutcome::Abbreviated {
                input: "db:s:v".to_owned(),
                resolved: "db:schema:validate",
            }
        );
        assert_eq!(
            resolve_command_name("mig:m"),
            ResolveOutcome::Abbreviated {
                input: "mig:m".to_owned(),
                resolved: "migrations:migrate",
            }
        );
        assert_eq!(
            resolve_command_name("g:t"),
            ResolveOutcome::Abbreviated {
                input: "g:t".to_owned(),
                resolved: "generate:ts",
            }
        );

        // Single-segment abbreviations.
        assert_eq!(
            resolve_command_name("ab"),
            ResolveOutcome::Abbreviated {
                input: "ab".to_owned(),
                resolved: "about",
            }
        );
        assert_eq!(
            resolve_command_name("doc"),
            ResolveOutcome::Abbreviated {
                input: "doc".to_owned(),
                resolved: "doctor",
            }
        );
        assert_eq!(
            resolve_command_name("ser"),
            ResolveOutcome::Abbreviated {
                input: "ser".to_owned(),
                resolved: "serve",
            }
        );
        assert_eq!(
            resolve_command_name("comp"),
            ResolveOutcome::Abbreviated {
                input: "comp".to_owned(),
                resolved: "completions",
            }
        );

        // Ambiguous abbreviations (`m:r` matches `make:resource` and `migrations:rollback`;
        // `m:m` matches `make:mapper`, `make:migration`, `migrations:migrate`).
        match resolve_command_name("m:r") {
            ResolveOutcome::Ambiguous { candidates, .. } => {
                let names: Vec<&str> = candidates.iter().map(|s| s.name).collect();
                assert_eq!(names, vec!["make:resource", "migrations:rollback"]);
            }
            other => panic!("expected Ambiguous for `m:r`, got {other:?}"),
        }

        match resolve_command_name("m:m") {
            ResolveOutcome::Ambiguous { candidates, .. } => {
                let names: Vec<&str> = candidates.iter().map(|s| s.name).collect();
                assert_eq!(
                    names,
                    vec!["make:mapper", "make:migration", "migrations:migrate"]
                );
            }
            other => panic!("expected Ambiguous for `m:m`, got {other:?}"),
        }
    }

    #[test]
    fn suggests_close_typos_and_marks_garbage_unknown() {
        match resolve_command_name("make:resorce") {
            ResolveOutcome::DidYouMean { suggestions, .. } => {
                assert_eq!(suggestions[0].name, "make:resource");
            }
            other => panic!("expected DidYouMean, got {other:?}"),
        }

        assert_eq!(
            resolve_command_name("zzzzzz_nonexistent"),
            ResolveOutcome::Unknown {
                input: "zzzzzz_nonexistent".to_owned(),
            }
        );
    }

    #[test]
    fn rewrites_argv_skipping_global_flags_and_help() {
        let mut non_int = NonInteractivePrompter;

        let rewritten = rewrite_argv(
            vec![
                "veyrheim".to_owned(),
                "-n".to_owned(),
                "--color".to_owned(),
                "always".to_owned(),
                "r:l".to_owned(),
                "--api-only".to_owned(),
            ],
            &mut non_int,
            Theme::plain(),
        )
        .unwrap();
        assert_eq!(
            rewritten,
            vec![
                "veyrheim",
                "-n",
                "--color",
                "always",
                "route:list",
                "--api-only"
            ]
        );

        // Help and version flags pass through untouched.
        let help_args = vec!["veyrheim".to_owned(), "--help".to_owned()];
        assert_eq!(
            rewrite_argv(help_args.clone(), &mut non_int, Theme::plain()).unwrap(),
            help_args
        );

        // Non-interactive ambiguous command errors cleanly with candidates.
        let err = rewrite_argv(
            vec!["veyrheim".to_owned(), "m:m".to_owned()],
            &mut non_int,
            Theme::plain(),
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("ambiguous"));
        assert!(msg.contains("make:mapper"));
        assert!(msg.contains("migrations:migrate"));

        // Non-interactive typo errors cleanly with suggestions.
        let typo_err = rewrite_argv(
            vec!["veyrheim".to_owned(), "make:resorce".to_owned()],
            &mut non_int,
            Theme::plain(),
        )
        .unwrap_err();
        assert!(typo_err.to_string().contains("make:resource"));
    }

    #[test]
    fn interactive_rewrite_disambiguates_and_handles_typo_cancel() {
        // Pick candidate #2 (`make:migration`) for ambiguous `m:m`.
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(Cursor::new("2\n"), &mut out, true);
        let rewritten = rewrite_argv(
            vec!["veyrheim".to_owned(), "m:m".to_owned(), "init".to_owned()],
            &mut prompter,
            Theme::plain(),
        )
        .unwrap();
        assert_eq!(rewritten, vec!["veyrheim", "make:migration", "init"]);

        // Pick #1 (`make:resource`) for typo `make:resorce`.
        let mut out2 = Vec::new();
        let mut prompter2 = IoPrompter::new(Cursor::new("1\n"), &mut out2, true);
        let fixed = rewrite_argv(
            vec!["veyrheim".to_owned(), "make:resorce".to_owned()],
            &mut prompter2,
            Theme::plain(),
        )
        .unwrap();
        assert_eq!(fixed, vec!["veyrheim", "make:resource"]);

        // Pick Cancel (last item) for typo `make:resorce`.
        let suggestions_len = match resolve_command_name("make:resorce") {
            ResolveOutcome::DidYouMean { suggestions, .. } => suggestions.len(),
            other => panic!("expected DidYouMean, got {other:?}"),
        };
        let cancel_choice = format!("{}\n", suggestions_len + 1);
        let mut out3 = Vec::new();
        let mut prompter3 = IoPrompter::new(Cursor::new(cancel_choice), &mut out3, true);
        let err = rewrite_argv(
            vec!["veyrheim".to_owned(), "make:resorce".to_owned()],
            &mut prompter3,
            Theme::plain(),
        )
        .unwrap_err();
        assert!(err.downcast_ref::<PromptCancelled>().is_some());
    }

    #[test]
    fn command_palette_returns_selected_command_or_none_on_exit() {
        let index = ProjectIndex {
            package_name: Some("bookstore".to_owned()),
            has_orm: true,
            ..ProjectIndex::default()
        };

        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(Cursor::new("1\n"), &mut out, true);
        let chosen = prompt_command_palette(&mut prompter, &index, Theme::plain()).unwrap();
        assert_eq!(chosen.as_deref(), Some("make:resource"));
        let printed = String::from_utf8(out).unwrap();
        assert!(printed.contains("Project: bookstore · 0 resources · ORM"));

        // Selecting the last item ("Exit") returns Ok(None).
        let exit_idx = format!("{}\n", COMMAND_SPECS.len() + 1);
        let mut out2 = Vec::new();
        let mut prompter2 = IoPrompter::new(Cursor::new(exit_idx), &mut out2, true);
        let exited = prompt_command_palette(&mut prompter2, &index, Theme::plain()).unwrap();
        assert_eq!(exited, None);
    }
}

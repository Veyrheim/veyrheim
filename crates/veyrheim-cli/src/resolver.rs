//! Canonical command registry, Symfony Console-style abbreviation resolution, fuzzy typo
//! suggestions, and argv rewriting.

use anyhow::{Result, bail};

use crate::prompt::{PromptCancelled, Prompter, SelectItem};
use crate::theme::Theme;

/// Canonical display category for a `veyrheim` CLI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandGroup {
    /// General commands (`list`, `about`, `doctor`, `completions`).
    General,
    /// Project lifecycle commands (`new`, `serve`, `build`, `start`).
    Lifecycle,
    /// Application inspection, debugging, export, and cache commands.
    Inspect,
    /// Scaffolding and code-generation `make:*` commands.
    Make,
    /// Database management commands (`db:*`).
    Database,
    /// SQL migration commands (`migrations:*`).
    Migrations,
    /// Client code generation commands (`generate:*`).
    Codegen,
}

impl CommandGroup {
    /// All command groups in canonical display order.
    pub const ALL: &'static [Self] = &[
        Self::General,
        Self::Lifecycle,
        Self::Inspect,
        Self::Make,
        Self::Database,
        Self::Migrations,
        Self::Codegen,
    ];

    /// Returns the human-readable heading title for this command group.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Lifecycle => "Lifecycle",
            Self::Inspect => "Inspection & Debug",
            Self::Make => "Make (Code Generation)",
            Self::Database => "Database",
            Self::Migrations => "Migrations",
            Self::Codegen => "Codegen",
        }
    }
}

/// Canonical metadata for a single `veyrheim` CLI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    /// Canonical command name (for example `"make:resource"` or `"route:list"`).
    pub name: &'static str,
    /// Display group used by `veyrheim`, `veyrheim list`, and `veyrheim --help`.
    pub group: CommandGroup,
    /// Concise single-line description shown in listings and help output.
    pub description: &'static str,
    /// Visible aliases accepted as exact matches alongside [`Self::name`].
    pub aliases: &'static [&'static str],
}

/// Single source of truth for all 41 `veyrheim` CLI commands across all 7 command groups.
pub const COMMAND_SPECS: &[CommandSpec] = &[
    // General (4)
    CommandSpec {
        name: "list",
        group: CommandGroup::General,
        description: "List all available commands",
        aliases: &[],
    },
    CommandSpec {
        name: "about",
        group: CommandGroup::General,
        description: "Display application, project, and toolchain summary",
        aliases: &[],
    },
    CommandSpec {
        name: "doctor",
        group: CommandGroup::General,
        description: "Run diagnostic checks on toolchain, app, and database",
        aliases: &["check"],
    },
    CommandSpec {
        name: "completions",
        group: CommandGroup::General,
        description: "Generate shell completion scripts",
        aliases: &["completion"],
    },
    // Lifecycle (4)
    CommandSpec {
        name: "new",
        group: CommandGroup::Lifecycle,
        description: "Scaffold a new Veyrheim project",
        aliases: &[],
    },
    CommandSpec {
        name: "serve",
        group: CommandGroup::Lifecycle,
        description: "Run the development server with hot reload",
        aliases: &["dev"],
    },
    CommandSpec {
        name: "build",
        group: CommandGroup::Lifecycle,
        description: "Build the application binary",
        aliases: &[],
    },
    CommandSpec {
        name: "start",
        group: CommandGroup::Lifecycle,
        description: "Run the compiled production binary",
        aliases: &[],
    },
    // Inspection & Debug (8)
    CommandSpec {
        name: "route:list",
        group: CommandGroup::Inspect,
        description: "List all mounted HTTP routes",
        aliases: &["route-list", "debug:router", "debug-router"],
    },
    CommandSpec {
        name: "route:match",
        group: CommandGroup::Inspect,
        description: "Match an HTTP method and path against routes",
        aliases: &["route-match", "router:match", "router-match"],
    },
    CommandSpec {
        name: "debug:resource",
        group: CommandGroup::Inspect,
        description: "Inspect registered API resources",
        aliases: &["debug-resource"],
    },
    CommandSpec {
        name: "debug:security",
        group: CommandGroup::Inspect,
        description: "Inspect authenticator, voters, and security rules",
        aliases: &["debug-security"],
    },
    CommandSpec {
        name: "debug:state",
        group: CommandGroup::Inspect,
        description: "Inspect container state, hooks, and handler bindings",
        aliases: &["debug-state", "debug:container", "debug-container"],
    },
    CommandSpec {
        name: "openapi:export",
        group: CommandGroup::Inspect,
        description: "Export the OpenAPI 3.1 JSON specification",
        aliases: &["openapi-export", "api:openapi:export"],
    },
    CommandSpec {
        name: "hydra:export",
        group: CommandGroup::Inspect,
        description: "Export the Hydra ApiDocumentation JSON-LD document",
        aliases: &["hydra-export", "api:hydra:export"],
    },
    CommandSpec {
        name: "cache:purge",
        group: CommandGroup::Inspect,
        description: "Purge HTTP cache entries by IRI",
        aliases: &["cache-purge", "cache:clear", "cache-clear"],
    },
    // Make (Code Generation) (13)
    CommandSpec {
        name: "make:resource",
        group: CommandGroup::Make,
        description: "Generate a resource contract, provider, and processor",
        aliases: &["make-resource"],
    },
    CommandSpec {
        name: "make:entity",
        group: CommandGroup::Make,
        description: "Generate a SeaORM entity",
        aliases: &["make-entity"],
    },
    CommandSpec {
        name: "make:mapper",
        group: CommandGroup::Make,
        description: "Generate entity-to-resource and filterable column mappers",
        aliases: &["make-mapper"],
    },
    CommandSpec {
        name: "make:provider",
        group: CommandGroup::Make,
        description: "Generate a state provider skeleton",
        aliases: &["make-provider"],
    },
    CommandSpec {
        name: "make:processor",
        group: CommandGroup::Make,
        description: "Generate a state processor skeleton",
        aliases: &["make-processor"],
    },
    CommandSpec {
        name: "make:dto",
        group: CommandGroup::Make,
        description: "Generate a request or response DTO",
        aliases: &["make-dto"],
    },
    CommandSpec {
        name: "make:voter",
        group: CommandGroup::Make,
        description: "Generate a SecurityVoter skeleton",
        aliases: &["make-voter"],
    },
    CommandSpec {
        name: "make:authenticator",
        group: CommandGroup::Make,
        description: "Generate an Authenticator skeleton",
        aliases: &["make-authenticator"],
    },
    CommandSpec {
        name: "make:hook",
        group: CommandGroup::Make,
        description: "Generate a LifecycleHook skeleton",
        aliases: &["make-hook"],
    },
    CommandSpec {
        name: "make:filter",
        group: CommandGroup::Make,
        description: "Generate a custom Filter skeleton",
        aliases: &["make-filter"],
    },
    CommandSpec {
        name: "make:test",
        group: CommandGroup::Make,
        description: "Generate an integration test skeleton",
        aliases: &["make-test"],
    },
    CommandSpec {
        name: "make:seeder",
        group: CommandGroup::Make,
        description: "Generate a SQL or Rust database seeder",
        aliases: &["make-seeder"],
    },
    CommandSpec {
        name: "make:migration",
        group: CommandGroup::Make,
        description: "Generate a new SQL migration file",
        aliases: &["make-migration"],
    },
    // Database (5)
    CommandSpec {
        name: "db:create",
        group: CommandGroup::Database,
        description: "Create the configured database",
        aliases: &["db-create"],
    },
    CommandSpec {
        name: "db:drop",
        group: CommandGroup::Database,
        description: "Drop the configured database",
        aliases: &["db-drop"],
    },
    CommandSpec {
        name: "db:query",
        group: CommandGroup::Database,
        description: "Execute an ad-hoc SQL query",
        aliases: &["db-query"],
    },
    CommandSpec {
        name: "db:seed",
        group: CommandGroup::Database,
        description: "Run database seeders",
        aliases: &["db-seed"],
    },
    CommandSpec {
        name: "db:schema:validate",
        group: CommandGroup::Database,
        description: "Validate database schema against SeaORM entities",
        aliases: &["db-schema-validate", "schema:validate"],
    },
    // Migrations (6)
    CommandSpec {
        name: "migrations:generate",
        group: CommandGroup::Migrations,
        description: "Generate a new SQL migration file",
        aliases: &["migrations-generate", "migration:generate"],
    },
    CommandSpec {
        name: "migrations:diff",
        group: CommandGroup::Migrations,
        description: "Generate a migration from SeaORM entity schema diff",
        aliases: &["migrations-diff", "migration:diff"],
    },
    CommandSpec {
        name: "migrations:migrate",
        group: CommandGroup::Migrations,
        description: "Apply pending database migrations",
        aliases: &["migrations-migrate", "migration:up"],
    },
    CommandSpec {
        name: "migrations:rollback",
        group: CommandGroup::Migrations,
        description: "Roll back applied database migrations",
        aliases: &["migrations-rollback", "migration:down"],
    },
    CommandSpec {
        name: "migrations:status",
        group: CommandGroup::Migrations,
        description: "Show applied and pending migrations",
        aliases: &["migrations-status", "migration:status"],
    },
    CommandSpec {
        name: "migrations:fresh",
        group: CommandGroup::Migrations,
        description: "Drop all tables and re-apply all migrations",
        aliases: &["migrations-fresh", "migration:fresh"],
    },
    // Codegen (1)
    CommandSpec {
        name: "generate:ts",
        group: CommandGroup::Codegen,
        description: "Generate TypeScript types and Hydra client from OpenAPI",
        aliases: &["generate-ts"],
    },
];

/// Returns all commands grouped in canonical display order for `veyrheim`, `veyrheim list`, and
/// `veyrheim --help`.
#[must_use]
pub fn grouped_commands() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    CommandGroup::ALL
        .iter()
        .map(|&group| {
            let mut entries: Vec<(&'static str, &'static str)> = COMMAND_SPECS
                .iter()
                .filter(|spec| spec.group == group)
                .map(|spec| (spec.name, spec.description))
                .collect();
            entries.sort_by_key(|(name, _)| *name);
            (group.title(), entries)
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
        /// Matching candidate commands sorted alphabetically.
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

    // 2. Colon-segment prefix matching (Symfony Console shorthand), followed by namespace-prefix
    // matching for inputs like `make`, `make:`, `db`, or `db:schema`.
    let (normalized, trailing_colon) = lower
        .strip_suffix(':')
        .map_or((lower.as_str(), false), |prefix| (prefix, true));
    let input_segments: Vec<&str> = normalized.split(':').collect();
    if !input_segments.is_empty() && input_segments.iter().all(|seg| !seg.is_empty()) {
        if !trailing_colon {
            let exact_len_matches = match_segment_prefixes(&input_segments, false);
            match exact_len_matches.len() {
                1 => {
                    return ResolveOutcome::Abbreviated {
                        input: trimmed.to_owned(),
                        resolved: exact_len_matches[0].name,
                    };
                }
                n if n > 1 => {
                    return ResolveOutcome::Ambiguous {
                        input: trimmed.to_owned(),
                        candidates: exact_len_matches,
                    };
                }
                _ => {}
            }
        }

        let namespace_matches = match_segment_prefixes(&input_segments, true);
        match namespace_matches.len() {
            1 => {
                return ResolveOutcome::Abbreviated {
                    input: trimmed.to_owned(),
                    resolved: namespace_matches[0].name,
                };
            }
            n if n > 1 => {
                return ResolveOutcome::Ambiguous {
                    input: trimmed.to_owned(),
                    candidates: namespace_matches,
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

fn match_segment_prefixes(
    input_segments: &[&str],
    namespace_only: bool,
) -> Vec<&'static CommandSpec> {
    let mut matches: Vec<&'static CommandSpec> = COMMAND_SPECS
        .iter()
        .filter(|spec| {
            let candidate_segments: Vec<&str> = spec.name.split(':').collect();
            let len_matches = if namespace_only {
                candidate_segments.len() > input_segments.len()
            } else {
                candidate_segments.len() == input_segments.len()
            };
            len_matches
                && input_segments
                    .iter()
                    .zip(candidate_segments.iter())
                    .all(|(in_seg, cand_seg)| cand_seg.starts_with(in_seg))
        })
        .collect();
    matches.sort_by_key(|spec| spec.name);
    matches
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
        for (title, cmds) in &grouped {
            assert!(
                cmds.windows(2).all(|w| w[0].0 < w[1].0),
                "commands in group `{title}` are not sorted alphabetically"
            );
        }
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
    fn resolves_namespace_prefixes_to_all_matching_subcommands() {
        let assert_ambiguous = |input: &str, expected: &[&str]| match resolve_command_name(input) {
            ResolveOutcome::Ambiguous { candidates, .. } => {
                let names: Vec<&str> = candidates.iter().map(|s| s.name).collect();
                assert_eq!(names, expected, "unexpected candidates for `{input}`");
            }
            other => panic!("expected Ambiguous for `{input}`, got {other:?}"),
        };

        let expected_make = [
            "make:authenticator",
            "make:dto",
            "make:entity",
            "make:filter",
            "make:hook",
            "make:mapper",
            "make:migration",
            "make:processor",
            "make:provider",
            "make:resource",
            "make:seeder",
            "make:test",
            "make:voter",
        ];
        assert_ambiguous("make", &expected_make);
        assert_ambiguous("make:", &expected_make);

        assert_ambiguous(
            "db",
            &[
                "db:create",
                "db:drop",
                "db:query",
                "db:schema:validate",
                "db:seed",
            ],
        );

        let expected_migrations = [
            "migrations:diff",
            "migrations:fresh",
            "migrations:generate",
            "migrations:migrate",
            "migrations:rollback",
            "migrations:status",
        ];
        assert_ambiguous("migrations", &expected_migrations);
        assert_ambiguous("migration", &expected_migrations);

        assert_ambiguous(
            "debug",
            &["debug:resource", "debug:security", "debug:state"],
        );
        assert_ambiguous("route", &["route:list", "route:match"]);

        for input in ["db:schema", "db:schema:"] {
            assert_eq!(
                resolve_command_name(input),
                ResolveOutcome::Abbreviated {
                    input: input.to_owned(),
                    resolved: "db:schema:validate",
                }
            );
        }

        assert_eq!(
            resolve_command_name("generate"),
            ResolveOutcome::Abbreviated {
                input: "generate".to_owned(),
                resolved: "generate:ts",
            }
        );

        assert_ambiguous(
            "d:",
            &[
                "db:create",
                "db:drop",
                "db:query",
                "db:schema:validate",
                "db:seed",
                "debug:resource",
                "debug:security",
                "debug:state",
            ],
        );

        assert_eq!(
            resolve_command_name("d"),
            ResolveOutcome::Abbreviated {
                input: "d".to_owned(),
                resolved: "doctor",
            }
        );

        assert_eq!(
            resolve_command_name("::"),
            ResolveOutcome::Unknown {
                input: "::".to_owned(),
            }
        );
    }

    #[test]
    fn rewrites_namespace_prefixes_in_interactive_and_non_interactive_modes() {
        let expected_make = [
            "make:authenticator",
            "make:dto",
            "make:entity",
            "make:filter",
            "make:hook",
            "make:mapper",
            "make:migration",
            "make:processor",
            "make:provider",
            "make:resource",
            "make:seeder",
            "make:test",
            "make:voter",
        ];
        let expected_db = [
            "db:create",
            "db:drop",
            "db:query",
            "db:schema:validate",
            "db:seed",
        ];

        // Non-interactive `rewrite_argv` lists every matching subcommand in alphabetical order.
        let mut non_int = NonInteractivePrompter;
        let make_err = rewrite_argv(
            vec!["veyrheim".to_owned(), "make".to_owned()],
            &mut non_int,
            Theme::plain(),
        )
        .unwrap_err()
        .to_string();
        assert!(make_err.contains("ambiguous"));
        assert!(
            make_err.contains(&expected_make.join(", ")),
            "expected alphabetical make candidates in error message: {make_err}"
        );

        let db_err = rewrite_argv(
            vec!["veyrheim".to_owned(), "db".to_owned()],
            &mut non_int,
            Theme::plain(),
        )
        .unwrap_err()
        .to_string();
        assert!(db_err.contains("ambiguous"));
        assert!(
            db_err.contains(&expected_db.join(", ")),
            "expected alphabetical db candidates in error message: {db_err}"
        );

        // Interactive `rewrite_argv` for `make` picking item 13 (`make:voter`).
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(Cursor::new("13\n"), &mut out, true);
        let rewritten = rewrite_argv(
            vec!["veyrheim".to_owned(), "make".to_owned(), "init".to_owned()],
            &mut prompter,
            Theme::plain(),
        )
        .unwrap();
        assert_eq!(rewritten, vec!["veyrheim", "make:voter", "init"]);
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
}

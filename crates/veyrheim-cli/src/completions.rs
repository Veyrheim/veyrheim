//! Shell completion script generator (`veyrheim completions`), dynamic shell registration,
//! RC file installer, and project-aware value completers.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Command;
use clap::builder::StyledStr;
use clap_complete::engine::CompletionCandidate;
use clap_complete::env::{Bash, Elvish, EnvCompleter, Fish, Powershell, Zsh};
use clap_complete::{Shell, generate};

use crate::project_index::ProjectIndex;

/// Supported target shells for completion script generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionShell {
    /// Bourne-again shell (`bash`).
    Bash,
    /// Z shell (`zsh`).
    Zsh,
    /// Friendly interactive shell (`fish`).
    Fish,
    /// Elvish shell (`elvish`).
    Elvish,
    /// PowerShell (`powershell`, `ps`, `pwsh`).
    PowerShell,
}

impl CompletionShell {
    /// Parses a shell name into a [`CompletionShell`] variant.
    ///
    /// Accepts `bash`, `zsh`, `fish`, `elvish`, `powershell`, `ps`, and `pwsh`
    /// (case-insensitive, surrounding whitespace ignored).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not a supported shell name.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bash" => Ok(Self::Bash),
            "zsh" => Ok(Self::Zsh),
            "fish" => Ok(Self::Fish),
            "elvish" => Ok(Self::Elvish),
            "powershell" | "ps" | "pwsh" => Ok(Self::PowerShell),
            other => bail!(
                "unsupported shell `{other}` (expected one of: bash, zsh, fish, elvish, powershell)"
            ),
        }
    }

    const fn to_clap_shell(self) -> Shell {
        match self {
            Self::Bash => Shell::Bash,
            Self::Zsh => Shell::Zsh,
            Self::Fish => Shell::Fish,
            Self::Elvish => Shell::Elvish,
            Self::PowerShell => Shell::PowerShell,
        }
    }
}

/// Generates a static shell completion script for `cmd` under the binary name `bin_name`.
#[must_use]
pub fn generate_completions(shell: CompletionShell, cmd: &mut Command, bin_name: &str) -> String {
    let mut buffer = Vec::new();
    generate(shell.to_clap_shell(), cmd, bin_name, &mut buffer);
    String::from_utf8_lossy(&buffer).into_owned()
}

/// Generates a dynamic shell completion registration script backed by `COMPLETE=<shell>`.
///
/// # Errors
///
/// Returns an error if the underlying `clap_complete` registration writer fails.
pub fn generate_dynamic_registration(shell: CompletionShell, bin_name: &str) -> Result<String> {
    let completer: &dyn EnvCompleter = match shell {
        CompletionShell::Bash => &Bash,
        CompletionShell::Zsh => &Zsh,
        CompletionShell::Fish => &Fish,
        CompletionShell::Elvish => &Elvish,
        CompletionShell::PowerShell => &Powershell,
    };
    let mut buf = Vec::new();
    completer
        .write_registration("COMPLETE", bin_name, bin_name, bin_name, &mut buf)
        .with_context(|| {
            format!("failed to generate dynamic completion registration for {shell:?}")
        })?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Returns the single-line shell RC snippet that enables dynamic completions for `bin_name`.
#[must_use]
pub fn completion_install_snippet(shell: CompletionShell, bin_name: &str) -> String {
    match shell {
        CompletionShell::Bash => format!("source <(COMPLETE=bash {bin_name})"),
        CompletionShell::Zsh => format!("source <(COMPLETE=zsh {bin_name})"),
        CompletionShell::Fish => format!("COMPLETE=fish {bin_name} | source"),
        CompletionShell::Elvish => format!("eval (E:COMPLETE=elvish {bin_name} | slurp)"),
        CompletionShell::PowerShell => format!(
            "$env:COMPLETE='powershell'; {bin_name} | Out-String | Invoke-Expression; Remove-Item Env:COMPLETE"
        ),
    }
}

/// Returns the default user shell RC file path under `home_dir` for `shell`.
#[must_use]
pub fn default_rc_path(shell: CompletionShell, home_dir: &Path) -> Option<PathBuf> {
    match shell {
        CompletionShell::Bash => Some(home_dir.join(".bashrc")),
        CompletionShell::Zsh => Some(home_dir.join(".zshrc")),
        CompletionShell::Fish => Some(home_dir.join(".config/fish/config.fish")),
        CompletionShell::Elvish => Some(home_dir.join(".config/elvish/rc.elv")),
        CompletionShell::PowerShell => {
            Some(home_dir.join(".config/powershell/Microsoft.PowerShell_profile.ps1"))
        }
    }
}

/// Report returned by [`install_completions`] describing what was written or already present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCompletionReport {
    /// Target shell for which completions were installed.
    pub shell: CompletionShell,
    /// Path to the shell RC file that was created or updated.
    pub target_file: PathBuf,
    /// `true` if the completion snippet was already present and no changes were made.
    pub already_installed: bool,
    /// The shell snippet ensured in [`Self::target_file`].
    pub snippet: String,
}

/// Idempotently installs the dynamic completion registration snippet into the user's shell RC
/// file under `home_dir`.
///
/// # Errors
///
/// Returns an error if no default RC path exists for `shell`, or if creating parent directories,
/// reading, or writing the RC file fails.
pub fn install_completions(
    shell: CompletionShell,
    bin_name: &str,
    home_dir: &Path,
) -> Result<InstallCompletionReport> {
    let target_file = default_rc_path(shell, home_dir)
        .ok_or_else(|| anyhow::anyhow!("no default RC file path for shell {shell:?}"))?;
    let snippet = completion_install_snippet(shell, bin_name);

    let existing = if target_file.exists() {
        fs::read_to_string(&target_file)
            .with_context(|| format!("failed to read `{}`", target_file.display()))?
    } else {
        String::new()
    };

    if existing.lines().any(|line| line.trim() == snippet) {
        return Ok(InstallCompletionReport {
            shell,
            target_file,
            already_installed: true,
            snippet,
        });
    }

    if let Some(parent) = target_file.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory `{}`", parent.display()))?;
    }

    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    if !updated.is_empty() {
        updated.push('\n');
    }
    updated.push_str("# Veyrheim CLI dynamic shell completions\n");
    updated.push_str(&snippet);
    updated.push('\n');

    fs::write(&target_file, updated)
        .with_context(|| format!("failed to write `{}`", target_file.display()))?;

    Ok(InstallCompletionReport {
        shell,
        target_file,
        already_installed: false,
        snippet,
    })
}

fn filter_candidates(
    current: &OsStr,
    items: impl IntoIterator<Item = (String, Option<String>)>,
) -> Vec<CompletionCandidate> {
    let prefix = current.to_string_lossy().to_ascii_lowercase();
    items
        .into_iter()
        .filter(|(value, _)| value.to_ascii_lowercase().starts_with(&prefix))
        .map(|(value, help)| {
            let candidate = CompletionCandidate::new(value);
            match help {
                Some(h) if !h.is_empty() => candidate.help(Some(StyledStr::from(h))),
                _ => candidate,
            }
        })
        .collect()
}

fn complete_static(current: &OsStr, values: &[&str]) -> Vec<CompletionCandidate> {
    filter_candidates(current, values.iter().map(|&val| (val.to_owned(), None)))
}

/// Dynamic value completer for `#[derive(ApiResource)]` short names discovered in the current
/// project, showing each resource's base URI path as help text.
#[must_use]
pub fn complete_resource_names(current: &OsStr) -> Vec<CompletionCandidate> {
    let index = ProjectIndex::discover_cwd();
    filter_candidates(
        current,
        index
            .resources
            .into_iter()
            .map(|r| (r.short_name, Some(r.base_path))),
    )
}

/// Dynamic value completer for `SeaORM` entity names discovered in the current project, showing
/// each entity's SQL table name as help text.
#[must_use]
pub fn complete_entity_names(current: &OsStr) -> Vec<CompletionCandidate> {
    let index = ProjectIndex::discover_cwd();
    filter_candidates(
        current,
        index
            .entities
            .into_iter()
            .map(|e| (e.name, Some(e.table_name))),
    )
}

/// Dynamic value completer for route URI paths discovered in the current project.
#[must_use]
pub fn complete_route_paths(current: &OsStr) -> Vec<CompletionCandidate> {
    let index = ProjectIndex::discover_cwd();
    filter_candidates(
        current,
        index.route_paths.into_iter().map(|path| (path, None)),
    )
}

/// Dynamic value completer for standard HTTP methods.
#[must_use]
pub fn complete_http_methods(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(
        current,
        &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"],
    )
}

/// Dynamic value completer for CLI output formats (`table`, `json`).
#[must_use]
pub fn complete_output_formats(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["table", "json"])
}

/// Dynamic value completer for project database backends (`sqlite`, `postgres`, `mysql`).
#[must_use]
pub fn complete_db_kinds(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["sqlite", "postgres", "mysql"])
}

/// Dynamic value completer for OpenAPI documentation UIs (`swagger`, `scalar`, `redoc`, `all`,
/// `none`).
#[must_use]
pub fn complete_docs_uis(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["swagger", "scalar", "redoc", "all", "none"])
}

/// Dynamic value completer for state provider kinds (`item`, `collection`, `subresource`).
#[must_use]
pub fn complete_provider_kinds(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["item", "collection", "subresource"])
}

/// Dynamic value completer for state processor kinds (`create`, `update`, `delete`, `custom`,
/// `messenger`).
#[must_use]
pub fn complete_processor_kinds(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(
        current,
        &["create", "update", "delete", "custom", "messenger"],
    )
}

/// Dynamic value completer for DTO kinds (`input`, `output`, `both`).
#[must_use]
pub fn complete_dto_kinds(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["input", "output", "both"])
}

/// Dynamic value completer for authenticator kinds (`jwt`, `api-key`, `bearer`).
#[must_use]
pub fn complete_auth_kinds(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["jwt", "api-key", "bearer"])
}

/// Dynamic value completer for supported shell names (`bash`, `zsh`, `fish`, `elvish`,
/// `powershell`).
#[must_use]
pub fn complete_shells(current: &OsStr) -> Vec<CompletionCandidate> {
    complete_static(current, &["bash", "zsh", "fish", "elvish", "powershell"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_command() -> Command {
        Command::new("veyrheim")
            .about("Veyrheim CLI")
            .subcommand(Command::new("serve").about("Start development server"))
            .subcommand(Command::new("build").about("Build release binary"))
    }

    #[test]
    fn parses_supported_shells_and_aliases() {
        assert_eq!(
            CompletionShell::parse("bash").unwrap(),
            CompletionShell::Bash
        );
        assert_eq!(CompletionShell::parse("ZSH").unwrap(), CompletionShell::Zsh);
        assert_eq!(
            CompletionShell::parse("fish").unwrap(),
            CompletionShell::Fish
        );
        assert_eq!(
            CompletionShell::parse("elvish").unwrap(),
            CompletionShell::Elvish
        );
        assert_eq!(
            CompletionShell::parse("powershell").unwrap(),
            CompletionShell::PowerShell
        );
        assert_eq!(
            CompletionShell::parse("ps").unwrap(),
            CompletionShell::PowerShell
        );
        assert_eq!(
            CompletionShell::parse("pwsh").unwrap(),
            CompletionShell::PowerShell
        );
        assert!(CompletionShell::parse("csh").is_err());
    }

    #[test]
    fn generates_non_empty_scripts_for_all_shells() {
        let shells = [
            CompletionShell::Bash,
            CompletionShell::Zsh,
            CompletionShell::Fish,
            CompletionShell::Elvish,
            CompletionShell::PowerShell,
        ];

        for shell in shells {
            let mut cmd = sample_command();
            let script = generate_completions(shell, &mut cmd, "veyrheim");
            assert!(
                !script.trim().is_empty(),
                "expected non-empty completion script for {shell:?}"
            );
            assert!(
                script.contains("veyrheim"),
                "expected binary name in completion script for {shell:?}"
            );
            assert!(
                script.contains("serve"),
                "expected subcommand name in completion script for {shell:?}"
            );
        }
    }

    #[test]
    fn generates_dynamic_registration_for_all_shells() {
        let shells = [
            CompletionShell::Bash,
            CompletionShell::Zsh,
            CompletionShell::Fish,
            CompletionShell::Elvish,
            CompletionShell::PowerShell,
        ];

        for shell in shells {
            let script = generate_dynamic_registration(shell, "veyrheim").unwrap();
            assert!(
                !script.trim().is_empty(),
                "expected non-empty dynamic registration for {shell:?}"
            );
            assert!(
                script.contains("veyrheim"),
                "expected binary name in dynamic registration for {shell:?}"
            );
            if shell == CompletionShell::Zsh {
                assert!(
                    script.contains("#compdef veyrheim"),
                    "expected `#compdef veyrheim` in zsh registration, got:\n{script}"
                );
            }
        }
    }

    #[test]
    fn installs_completions_idempotently() {
        let home = std::env::temp_dir().join(format!(
            "veyrheim_cli_comp_install_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&home).unwrap();

        let first = install_completions(CompletionShell::Zsh, "veyrheim", &home).unwrap();
        assert!(!first.already_installed);
        assert_eq!(first.target_file, home.join(".zshrc"));
        assert_eq!(first.snippet, "source <(COMPLETE=zsh veyrheim)");
        let contents = fs::read_to_string(&first.target_file).unwrap();
        assert!(contents.contains(&first.snippet));

        // Second call is a no-op and reports already_installed.
        let second = install_completions(CompletionShell::Zsh, "veyrheim", &home).unwrap();
        assert!(second.already_installed);
        let contents_after = fs::read_to_string(&second.target_file).unwrap();
        assert_eq!(contents, contents_after);

        // Nested config dirs are created automatically (fish).
        let fish = install_completions(CompletionShell::Fish, "veyrheim", &home).unwrap();
        assert!(!fish.already_installed);
        assert!(fish.target_file.is_file());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn value_completers_filter_by_prefix_case_insensitively() {
        let methods: Vec<String> = complete_http_methods(OsStr::new("p"))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(methods, vec!["POST", "PUT", "PATCH"]);

        let formats: Vec<String> = complete_output_formats(OsStr::new(""))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(formats, vec!["table", "json"]);

        let dbs: Vec<String> = complete_db_kinds(OsStr::new("p"))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(dbs, vec!["postgres"]);

        let docs_all: Vec<String> = complete_docs_uis(OsStr::new(""))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(docs_all, vec!["swagger", "scalar", "redoc", "all", "none"]);

        let docs_s: Vec<String> = complete_docs_uis(OsStr::new("s"))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(docs_s, vec!["swagger", "scalar"]);

        let providers: Vec<String> = complete_provider_kinds(OsStr::new(""))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(providers, vec!["item", "collection", "subresource"]);

        let processors: Vec<String> = complete_processor_kinds(OsStr::new("m"))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(processors, vec!["messenger"]);

        let dtos: Vec<String> = complete_dto_kinds(OsStr::new(""))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(dtos, vec!["input", "output", "both"]);

        let auths: Vec<String> = complete_auth_kinds(OsStr::new(""))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(auths, vec!["jwt", "api-key", "bearer"]);

        let shells: Vec<String> = complete_shells(OsStr::new("z"))
            .into_iter()
            .map(|c| c.get_value().to_string_lossy().into_owned())
            .collect();
        assert_eq!(shells, vec!["zsh"]);
    }
}

//! Shell completion script generator (`veyrheim completions`).

use anyhow::{Result, bail};
use clap::Command;
use clap_complete::{Shell, generate};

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

/// Generates a shell completion script for `cmd` under the binary name `bin_name`.
#[must_use]
pub fn generate_completions(shell: CompletionShell, cmd: &mut Command, bin_name: &str) -> String {
    let mut buffer = Vec::new();
    generate(shell.to_clap_shell(), cmd, bin_name, &mut buffer);
    String::from_utf8_lossy(&buffer).into_owned()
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
}

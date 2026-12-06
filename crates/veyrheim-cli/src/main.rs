//! Entry point for the `veyrheim` command-line tool.

use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::CommandFactory;
use veyrheim_cli::prompt::TerminalPrompter;
use veyrheim_cli::resolver;
use veyrheim_cli::{Cli, ColorMode, Console, PromptCancelled, Theme, execute};

#[tokio::main]
async fn main() -> ExitCode {
    clap_complete::CompleteEnv::with_factory(Cli::command).complete();

    let raw_args: Vec<String> = std::env::args().collect();
    let (no_interaction, color_mode) = detect_early_flags(&raw_args);
    let stderr_theme = Theme::detect_stderr(color_mode);
    let mut prompter = TerminalPrompter::detect_with_theme(no_interaction, stderr_theme);

    let rewritten = match resolver::rewrite_argv(raw_args, &mut prompter, stderr_theme) {
        Ok(args) => args,
        Err(err) => return handle_error(&err, stderr_theme),
    };

    let cli = Cli::parse_from_styled(rewritten, color_mode);
    match execute(cli).await {
        Ok(output) => {
            if !output.is_empty() {
                let mut stdout = io::stdout().lock();
                let write_res = if output.ends_with('\n') {
                    stdout.write_all(output.as_bytes())
                } else {
                    writeln!(stdout, "{output}")
                };
                if let Err(err) = write_res
                    && err.kind() != io::ErrorKind::BrokenPipe
                {
                    let wrapped = anyhow::Error::new(err).context("failed writing to stdout");
                    return handle_error(&wrapped, stderr_theme);
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => handle_error(&err, stderr_theme),
    }
}

fn detect_early_flags(args: &[String]) -> (bool, ColorMode) {
    let mut no_interaction = false;
    let mut color_mode = ColorMode::Auto;
    let mut no_color = false;
    let mut i = 1;

    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--" => break,
            "-n" | "--no-interaction" => no_interaction = true,
            "--no-color" => no_color = true,
            "--color" => {
                if let Some(val) = args.get(i + 1)
                    && let Ok(parsed) = ColorMode::parse(val)
                {
                    color_mode = parsed;
                    i += 1;
                }
            }
            s if s.starts_with("--color=") => {
                if let Some(val) = s.strip_prefix("--color=")
                    && let Ok(parsed) = ColorMode::parse(val)
                {
                    color_mode = parsed;
                }
            }
            _ => {}
        }
        i += 1;
    }

    if no_color {
        color_mode = ColorMode::Never;
    }
    (no_interaction, color_mode)
}

fn handle_error(err: &anyhow::Error, stderr_theme: Theme) -> ExitCode {
    if err.is::<PromptCancelled>() {
        eprintln!("{}", stderr_theme.muted("Cancelled."));
        return ExitCode::from(130);
    }
    let rendered = Console::new(stderr_theme, false).render_error_chain(err);
    eprint!("{rendered}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn detect_early_flags_parses_interaction_color_precedence_and_separator() {
        assert_eq!(
            detect_early_flags(&args(&["veyrheim"])),
            (false, ColorMode::Auto)
        );
        assert_eq!(
            detect_early_flags(&args(&["veyrheim", "-n", "--color", "always"])),
            (true, ColorMode::Always)
        );
        assert_eq!(
            detect_early_flags(&args(&["veyrheim", "--no-interaction", "--color=never"])),
            (true, ColorMode::Never)
        );
        assert_eq!(
            detect_early_flags(&args(&["veyrheim", "--color=always", "--no-color"])),
            (false, ColorMode::Never)
        );
        assert_eq!(
            detect_early_flags(&args(&["veyrheim", "--", "-n", "--color=always"])),
            (false, ColorMode::Auto)
        );
    }

    #[test]
    fn handle_error_maps_prompt_cancelled_to_130_and_other_errors_to_failure() {
        let cancelled = anyhow::Error::new(PromptCancelled);
        assert_eq!(
            handle_error(&cancelled, Theme::plain()),
            ExitCode::from(130)
        );

        let other = anyhow::anyhow!("boom");
        assert_eq!(handle_error(&other, Theme::plain()), ExitCode::FAILURE);
    }
}

//! Symfony Console-style rendering primitives: banners, callouts, error chains, unified diffs,
//! file previews, and stderr spinners.

use std::fmt::Write as _;
use std::io::IsTerminal;
use std::time::Duration;

use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use similar::{ChangeTag, TextDiff};

use crate::theme::Theme;

/// High-level console renderer carrying a [`Theme`] and interactivity flag.
#[derive(Debug, Clone, Copy)]
pub struct Console {
    theme: Theme,
    interactive: bool,
}

impl Console {
    /// Creates a new console renderer with the given theme and interactivity setting.
    pub const fn new(theme: Theme, interactive: bool) -> Self {
        Self { theme, interactive }
    }

    /// Creates a plain, non-interactive console renderer that emits zero ANSI escapes.
    pub const fn plain() -> Self {
        Self {
            theme: Theme::plain(),
            interactive: false,
        }
    }

    /// Returns the active [`Theme`].
    pub const fn theme(&self) -> Theme {
        self.theme
    }

    /// Returns `true` when this console is attached to an interactive session.
    pub const fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Renders the Veyrheim CLI banner with an optional subtitle and horizontal rule.
    pub fn render_banner(&self, subtitle: Option<&str>) -> String {
        let header_plain = format!("◆ Veyrheim CLI v{}", crate::VERSION);
        let rule_len = header_plain
            .chars()
            .count()
            .max(subtitle.map_or(0, |s| s.chars().count()))
            .max(40);

        let mut out = String::new();
        let _ = writeln!(
            out,
            "{} {} {}",
            self.theme.accent("◆"),
            self.theme.heading("Veyrheim CLI"),
            self.theme.muted(&format!("v{}", crate::VERSION))
        );
        if let Some(sub) = subtitle
            && !sub.is_empty()
        {
            let _ = writeln!(out, "  {}", self.theme.muted(sub));
        }
        let _ = writeln!(out, "{}", self.theme.muted(&"─".repeat(rule_len)));
        out
    }

    /// Renders a section heading with a subtle underline.
    pub fn render_section(&self, title: &str) -> String {
        let rule = "─".repeat(title.chars().count().max(3));
        format!(
            "{}\n{}\n",
            self.theme.heading(title),
            self.theme.muted(&rule)
        )
    }

    /// Renders a success callout (`✓ ...`).
    pub fn render_success(&self, msg: &str) -> String {
        format!("{} {msg}\n", self.theme.success_bold("✓"))
    }

    /// Renders a warning callout (`! ...`).
    pub fn render_warning(&self, msg: &str) -> String {
        format!(
            "{} {}\n",
            self.theme.warning_bold("!"),
            self.theme.warning(msg)
        )
    }

    /// Renders an error callout (`✗ ...`).
    pub fn render_error(&self, msg: &str) -> String {
        format!("{} {}\n", self.theme.error_bold("✗"), self.theme.error(msg))
    }

    /// Renders an informational note callout (`◆ ...`).
    pub fn render_note(&self, msg: &str) -> String {
        format!("{} {msg}\n", self.theme.info("◆"))
    }

    /// Renders a tip callout (`▸ Tip: ...`).
    pub fn render_tip(&self, msg: &str) -> String {
        format!(
            "{} {} {}\n",
            self.theme.accent("▸"),
            self.theme.bold("Tip:"),
            self.theme.muted(msg)
        )
    }

    /// Formats an [`anyhow::Error`] and its causal chain cleanly.
    pub fn render_error_chain(&self, err: &anyhow::Error) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{} {}",
            self.theme.error_bold("✗ Error:"),
            self.theme.error(&err.to_string())
        );

        let causes: Vec<String> = err.chain().skip(1).map(ToString::to_string).collect();
        if !causes.is_empty() {
            let _ = writeln!(out, "{}", self.theme.muted("  Caused by:"));
            for (idx, cause) in causes.iter().enumerate() {
                let _ = writeln!(out, "    {} {cause}", self.theme.muted(&format!("{idx}:")));
            }
        }
        out
    }

    /// Renders a unified diff between `before` and `after` for `path`.
    pub fn render_diff(&self, path: &str, before: &str, after: &str) -> String {
        let diff = TextDiff::from_lines(before, after);
        let mut out = String::new();

        let _ = writeln!(out, "{}", self.theme.accent(&format!("--- a/{path}")));
        let _ = writeln!(out, "{}", self.theme.accent(&format!("+++ b/{path}")));

        let mut any_hunks = false;
        for group in diff.grouped_ops(3) {
            any_hunks = true;
            if let (Some(first), Some(last)) = (group.first(), group.last()) {
                let old_start = first.old_range().start + 1;
                let old_len = last.old_range().end - first.old_range().start;
                let new_start = first.new_range().start + 1;
                let new_len = last.new_range().end - first.new_range().start;
                let header = format!("@@ -{old_start},{old_len} +{new_start},{new_len} @@");
                let _ = writeln!(out, "{}", self.theme.info(&header));
            }
            for op in group {
                for change in diff.iter_changes(&op) {
                    let text = change.to_string_lossy();
                    let line = text.strip_suffix('\n').unwrap_or(&text);
                    let rendered = match change.tag() {
                        ChangeTag::Delete => self.theme.error(&format!("-{line}")),
                        ChangeTag::Insert => self.theme.success(&format!("+{line}")),
                        ChangeTag::Equal => format!(" {line}"),
                    };
                    let _ = writeln!(out, "{rendered}");
                }
            }
        }

        if !any_hunks {
            let _ = writeln!(out, "{}", self.theme.muted("  (no changes)"));
        }

        out
    }

    /// Renders a bounded preview of a newly generated file with line numbers.
    pub fn render_new_file_preview(&self, path: &str, contents: &str, max_lines: usize) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{} {}",
            self.theme.status_badge("CREATE"),
            self.theme.path(path)
        );

        let all_lines: Vec<&str> = contents.lines().collect();
        let limit = if max_lines == 0 {
            all_lines.len()
        } else {
            max_lines.min(all_lines.len())
        };
        let gutter_width = limit.max(1).to_string().len();

        for (idx, line) in all_lines.iter().take(limit).enumerate() {
            let num = format!("{:>gutter_width$}", idx + 1);
            let _ = writeln!(
                out,
                "  {} {} {}",
                self.theme.muted(&num),
                self.theme.muted("│"),
                self.theme.success(line)
            );
        }

        if all_lines.len() > limit {
            let remaining = all_lines.len() - limit;
            let _ = writeln!(
                out,
                "  {}",
                self.theme
                    .muted(&format!("… ({remaining} more line(s) omitted)"))
            );
        }
        out
    }
}

/// Non-intrusive stderr progress spinner that activates only on interactive TTYs.
pub struct Spinner {
    bar: Option<ProgressBar>,
}

impl Spinner {
    /// Starts a spinner on stderr when `enabled` is `true` and stderr is a terminal.
    pub fn start(message: &str, enabled: bool) -> Self {
        if !enabled || !std::io::stderr().is_terminal() {
            return Self { bar: None };
        }
        let bar = ProgressBar::with_draw_target(None, ProgressDrawTarget::stderr());
        let style = ProgressStyle::with_template("{spinner:.yellow} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_spinner())
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"]);
        bar.set_style(style);
        bar.set_message(message.to_owned());
        bar.enable_steady_tick(Duration::from_millis(80));
        Self { bar: Some(bar) }
    }

    /// Updates the spinner message if active.
    pub fn set_message(&self, msg: impl Into<String>) {
        if let Some(bar) = &self.bar {
            bar.set_message(msg.into());
        }
    }

    /// Stops and clears the spinner line from stderr.
    pub fn finish_and_clear(mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }

    /// Stops the spinner and leaves `msg` printed on stderr.
    pub fn finish_with_message(mut self, msg: impl Into<String>) {
        if let Some(bar) = self.bar.take() {
            bar.finish_with_message(msg.into());
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_banner_and_callouts_plain_and_colored() {
        let plain = Console::plain();
        assert!(!plain.is_interactive());
        assert!(!plain.theme().is_enabled());

        let banner = plain.render_banner(Some("Compile-time JSON-LD & Hydra APIs"));
        assert!(banner.contains("Veyrheim CLI"));
        assert!(banner.contains(crate::VERSION));
        assert!(banner.contains("Compile-time JSON-LD & Hydra APIs"));
        assert!(!banner.contains('\x1b'));

        assert_eq!(plain.render_success("Done"), "✓ Done\n");
        assert_eq!(plain.render_warning("Careful"), "! Careful\n");
        assert_eq!(plain.render_error("Boom"), "✗ Boom\n");
        assert_eq!(plain.render_note("FYI"), "◆ FYI\n");
        assert_eq!(plain.render_tip("Use --dry-run"), "▸ Tip: Use --dry-run\n");

        let section = plain.render_section("Resources");
        assert!(section.starts_with("Resources\n"));
        assert!(!section.contains('\x1b'));

        let colored = Console::new(Theme::colored(), true);
        assert!(colored.is_interactive());
        assert!(colored.render_banner(None).contains('\x1b'));
        assert!(colored.render_success("Done").contains('\x1b'));
        assert!(colored.render_warning("Careful").contains('\x1b'));
        assert!(colored.render_error("Boom").contains('\x1b'));
    }

    #[test]
    fn renders_error_chain_with_causes() {
        let root = anyhow::anyhow!("connection refused");
        let mid = root.context("failed to connect to PostgreSQL");
        let top = mid.context("migrations:status failed");

        let rendered = Console::plain().render_error_chain(&top);
        assert!(rendered.contains("✗ Error: migrations:status failed"));
        assert!(rendered.contains("Caused by:"));
        assert!(rendered.contains("0: failed to connect to PostgreSQL"));
        assert!(rendered.contains("1: connection refused"));
        assert!(!rendered.contains('\x1b'));
    }

    #[test]
    fn renders_unified_diff_plain_and_colored() {
        let before = "line 1\nold line\nline 3\n";
        let after = "line 1\nnew line\nline 3\n";

        let plain = Console::plain().render_diff("src/lib.rs", before, after);
        assert!(plain.contains("--- a/src/lib.rs"));
        assert!(plain.contains("+++ b/src/lib.rs"));
        assert!(plain.contains("@@ "));
        assert!(plain.contains("-old line"));
        assert!(plain.contains("+new line"));
        assert!(!plain.contains('\x1b'));

        let colored =
            Console::new(Theme::colored(), false).render_diff("src/lib.rs", before, after);
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("-old line"));
        assert!(colored.contains("+new line"));
    }

    #[test]
    fn renders_new_file_preview_with_truncation() {
        let content = "line1\nline2\nline3\nline4\n";
        let preview = Console::plain().render_new_file_preview("src/book/mod.rs", content, 2);
        assert!(preview.contains("CREATE src/book/mod.rs"));
        assert!(preview.contains("line1"));
        assert!(preview.contains("line2"));
        assert!(!preview.contains("line3"));
        assert!(preview.contains("2 more line(s) omitted"));
        assert!(!preview.contains('\x1b'));
    }

    #[test]
    fn disabled_spinner_is_safe() {
        let spinner = Spinner::start("Inspecting project...", false);
        spinner.set_message("Still inspecting...");
        spinner.finish_and_clear();

        let spinner2 = Spinner::start("Working...", false);
        spinner2.finish_with_message("Done");

        let _spinner3 = Spinner::start("Dropped...", false);
    }
}

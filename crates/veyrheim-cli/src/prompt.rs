//! Zero-dependency interactive prompt abstraction backed by safe `std::io` streams.

use std::io::{self, BufRead, IsTerminal, Write};

use anyhow::{Result, bail};

/// Abstraction for prompting the user interactively or falling back to defaults in
/// non-interactive mode.
pub trait Prompter {
    /// Returns `true` when prompts can read interactive user input.
    fn is_interactive(&self) -> bool;

    /// Prompts for a free-form text value, optionally falling back to `default`.
    ///
    /// # Errors
    ///
    /// Returns an error on I/O failure or when non-interactive mode has no default value.
    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String>;

    /// Prompts for a yes/no confirmation.
    ///
    /// # Errors
    ///
    /// Returns an error on I/O failure or invalid response in interactive mode.
    fn confirm(&mut self, label: &str, default: bool) -> Result<bool>;

    /// Prompts the user to select a single item from `choices`, returning its 0-based index.
    ///
    /// # Errors
    ///
    /// Returns an error if `choices` is empty, `default_idx` is out of bounds, or input is invalid.
    fn select(&mut self, label: &str, choices: &[&str], default_idx: usize) -> Result<usize>;

    /// Prompts the user to select zero or more items from `choices`, returning 0-based indices.
    ///
    /// # Errors
    ///
    /// Returns an error on I/O failure or if an entered choice is out of range.
    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>>;
}

/// [`Prompter`] implementation over any [`BufRead`] input and [`Write`] output stream.
pub struct IoPrompter<R, W> {
    reader: R,
    writer: W,
    interactive: bool,
}

impl<R: BufRead, W: Write> IoPrompter<R, W> {
    /// Creates a new stream-backed prompter.
    pub const fn new(reader: R, writer: W, interactive: bool) -> Self {
        Self {
            reader,
            writer,
            interactive,
        }
    }

    fn read_line(&mut self) -> Result<String> {
        let mut buf = String::new();
        self.reader.read_line(&mut buf)?;
        Ok(buf.trim().to_owned())
    }
}

impl<R: BufRead, W: Write> Prompter for IoPrompter<R, W> {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        if !self.interactive {
            return default.map(ToOwned::to_owned).ok_or_else(|| {
                anyhow::anyhow!("missing required value for `{label}` in non-interactive mode")
            });
        }

        if let Some(def) = default {
            write!(self.writer, "{label} [{def}]: ")?;
        } else {
            write!(self.writer, "{label}: ")?;
        }
        self.writer.flush()?;

        let line = self.read_line()?;
        if line.is_empty() {
            if let Some(def) = default {
                return Ok(def.to_owned());
            }
            bail!("a value is required for `{label}`");
        }
        Ok(line)
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        if !self.interactive {
            return Ok(default);
        }

        let hint = if default { "Y/n" } else { "y/N" };
        write!(self.writer, "{label} [{hint}]: ")?;
        self.writer.flush()?;

        let line = self.read_line()?;
        if line.is_empty() {
            return Ok(default);
        }
        match line.to_ascii_lowercase().as_str() {
            "y" | "yes" | "true" | "1" => Ok(true),
            "n" | "no" | "false" | "0" => Ok(false),
            other => bail!("invalid confirmation `{other}` (expected `y` or `n`)"),
        }
    }

    fn select(&mut self, label: &str, choices: &[&str], default_idx: usize) -> Result<usize> {
        if choices.is_empty() {
            bail!("cannot select from an empty choice list for `{label}`");
        }
        if default_idx >= choices.len() {
            bail!(
                "default index {default_idx} is out of bounds for `{label}` ({} choices)",
                choices.len()
            );
        }
        if !self.interactive {
            return Ok(default_idx);
        }

        writeln!(self.writer, "{label}:")?;
        for (idx, choice) in choices.iter().enumerate() {
            let marker = if idx == default_idx { "*" } else { " " };
            writeln!(self.writer, "  {marker} [{}] {choice}", idx + 1)?;
        }
        write!(self.writer, "Select [{}]: ", default_idx + 1)?;
        self.writer.flush()?;

        let line = self.read_line()?;
        if line.is_empty() {
            return Ok(default_idx);
        }

        resolve_choice_token(&line, choices)
    }

    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>> {
        if !self.interactive {
            return Ok(defaults
                .iter()
                .copied()
                .filter(|&i| i < choices.len())
                .collect());
        }

        writeln!(self.writer, "{label}:")?;
        for (idx, choice) in choices.iter().enumerate() {
            let marker = if defaults.contains(&idx) { "x" } else { " " };
            writeln!(self.writer, "  [{marker}] [{}] {choice}", idx + 1)?;
        }

        let default_display = if defaults.is_empty() {
            "none".to_owned()
        } else {
            defaults
                .iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        write!(
            self.writer,
            "Select comma-separated indices/names or `all` [{default_display}]: "
        )?;
        self.writer.flush()?;

        let line = self.read_line()?;
        if line.is_empty() {
            return Ok(defaults
                .iter()
                .copied()
                .filter(|&i| i < choices.len())
                .collect());
        }

        if line.eq_ignore_ascii_case("all") {
            return Ok((0..choices.len()).collect());
        }
        if line.eq_ignore_ascii_case("none") {
            return Ok(Vec::new());
        }

        let mut selected = Vec::new();
        for token in line.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let idx = resolve_choice_token(token, choices)?;
            if !selected.contains(&idx) {
                selected.push(idx);
            }
        }
        Ok(selected)
    }
}

fn resolve_choice_token(token: &str, choices: &[&str]) -> Result<usize> {
    if let Ok(one_based) = token.parse::<usize>() {
        if one_based >= 1 && one_based <= choices.len() {
            return Ok(one_based - 1);
        }
        bail!(
            "selection `{token}` is out of range (expected 1..={})",
            choices.len()
        );
    }

    if let Some(idx) = choices.iter().position(|c| c.eq_ignore_ascii_case(token)) {
        return Ok(idx);
    }

    bail!("unknown choice `{token}`")
}

/// Terminal-backed [`Prompter`] that auto-detects TTY interactivity.
pub struct TerminalPrompter {
    interactive: bool,
}

impl TerminalPrompter {
    /// Detects whether stdin and stdout are attached to a terminal unless `no_interaction` is set.
    pub fn detect(no_interaction: bool) -> Self {
        let interactive =
            !no_interaction && io::stdin().is_terminal() && io::stdout().is_terminal();
        Self { interactive }
    }
}

impl Prompter for TerminalPrompter {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut inner = IoPrompter::new(stdin.lock(), stdout.lock(), self.interactive);
        inner.text(label, default)
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut inner = IoPrompter::new(stdin.lock(), stdout.lock(), self.interactive);
        inner.confirm(label, default)
    }

    fn select(&mut self, label: &str, choices: &[&str], default_idx: usize) -> Result<usize> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut inner = IoPrompter::new(stdin.lock(), stdout.lock(), self.interactive);
        inner.select(label, choices, default_idx)
    }

    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut inner = IoPrompter::new(stdin.lock(), stdout.lock(), self.interactive);
        inner.multi_select(label, choices, defaults)
    }
}

/// [`Prompter`] that is always non-interactive and returns defaults immediately.
#[derive(Debug, Default, Clone, Copy)]
pub struct NonInteractivePrompter;

impl Prompter for NonInteractivePrompter {
    fn is_interactive(&self) -> bool {
        false
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        let mut inner = IoPrompter::new(io::empty(), io::sink(), false);
        inner.text(label, default)
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        let mut inner = IoPrompter::new(io::empty(), io::sink(), false);
        inner.confirm(label, default)
    }

    fn select(&mut self, label: &str, choices: &[&str], default_idx: usize) -> Result<usize> {
        let mut inner = IoPrompter::new(io::empty(), io::sink(), false);
        inner.select(label, choices, default_idx)
    }

    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>> {
        let mut inner = IoPrompter::new(io::empty(), io::sink(), false);
        inner.multi_select(label, choices, defaults)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn interactive_scripted_prompts_work() {
        let input = Cursor::new("Book\n\nyes\n2\n1,patch\nall\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        assert!(prompter.is_interactive());
        assert_eq!(prompter.text("Resource name", None).unwrap(), "Book");
        assert_eq!(
            prompter.text("Base path", Some("/api/books")).unwrap(),
            "/api/books"
        );
        assert!(prompter.confirm("Generate ORM?", false).unwrap());
        assert_eq!(
            prompter
                .select("ID type", &["uuid", "i64", "String"], 0)
                .unwrap(),
            1
        );
        assert_eq!(
            prompter
                .multi_select("Operations", &["get", "post", "patch"], &[0])
                .unwrap(),
            vec![0, 2]
        );
        assert_eq!(
            prompter
                .multi_select("All ops", &["get", "post"], &[])
                .unwrap(),
            vec![0, 1]
        );
    }

    #[test]
    fn non_interactive_returns_defaults_and_errors_without_text_default() {
        let mut prompter = NonInteractivePrompter;
        assert!(!prompter.is_interactive());
        assert_eq!(
            prompter.text("Name", Some("default_name")).unwrap(),
            "default_name"
        );
        assert!(prompter.text("Required", None).is_err());
        assert!(prompter.confirm("Continue?", true).unwrap());
        assert_eq!(prompter.select("Choice", &["a", "b"], 1).unwrap(), 1);
        assert_eq!(
            prompter
                .multi_select("Multi", &["a", "b", "c"], &[0, 2])
                .unwrap(),
            vec![0, 2]
        );
    }
}

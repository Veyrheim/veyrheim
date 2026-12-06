//! Interactive prompt abstractions backed by `inquire` (on TTYs) and safe `std::io` streams
//! (for scripted tests and non-interactive fallback).

use std::fmt;
use std::io::{self, BufRead, IsTerminal, Write};

use anyhow::{Result, bail};
use inquire::autocompletion::Replacement;
use inquire::{Autocomplete, Confirm, CustomUserError, InquireError, MultiSelect, Select, Text};

use crate::console::Console;
use crate::theme::{ColorMode, Theme};

/// Maximum validation retry attempts in interactive text prompts before bailing.
const MAX_VALIDATION_RETRIES: usize = 16;

/// Error sentinel returned when the user cancels or interrupts an interactive prompt
/// (`Esc` or `Ctrl+C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptCancelled;

impl fmt::Display for PromptCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("prompt cancelled by user")
    }
}

impl std::error::Error for PromptCancelled {}

/// Rich option item for [`Prompter::select_items`] carrying a machine value, display label,
/// and optional description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectItem {
    /// Underlying machine value associated with this option.
    pub value: String,
    /// Primary display label shown in the selection list.
    pub label: String,
    /// Optional secondary explanation shown alongside the label.
    pub description: Option<String>,
}

impl SelectItem {
    /// Creates a new selection item whose label matches `value`, paired with `description`.
    pub fn new(value: impl Into<String>, description: impl Into<String>) -> Self {
        let value = value.into();
        let desc = description.into();
        let description = if desc.is_empty() { None } else { Some(desc) };
        Self {
            label: value.clone(),
            value,
            description,
        }
    }

    /// Creates a new selection item with an explicit `label` distinct from `value`.
    pub fn labeled(
        value: impl Into<String>,
        label: impl Into<String>,
        description: Option<String>,
    ) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description,
        }
    }
}

impl fmt::Display for SelectItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.description {
            Some(desc) if !desc.is_empty() => write!(f, "{} — {desc}", self.label),
            _ => f.write_str(&self.label),
        }
    }
}

/// Validation callback for [`TextPrompt`]: returns `Ok(())` when valid or `Err(message)` when
/// invalid.
pub type ValidatorFn<'a> = dyn Fn(&str) -> std::result::Result<(), String> + 'a;

/// Configuration for an enhanced text prompt with optional placeholder, help text, autocomplete
/// suggestions, and inline validation.
pub struct TextPrompt<'a> {
    /// Prompt question label.
    pub label: &'a str,
    /// Optional default value returned on empty submission or non-interactive fallback.
    pub default: Option<&'a str>,
    /// Optional placeholder hint shown inside an empty input field.
    pub placeholder: Option<&'a str>,
    /// Optional help message displayed below the input field.
    pub help: Option<&'a str>,
    /// Candidate strings used for fuzzy tab-completion.
    pub suggestions: &'a [String],
    /// Optional validation predicate run on submitted input.
    pub validator: Option<&'a ValidatorFn<'a>>,
}

impl<'a> TextPrompt<'a> {
    /// Creates a new [`TextPrompt`] for `label` with no default, suggestions, or validator.
    pub const fn new(label: &'a str) -> Self {
        Self {
            label,
            default: None,
            placeholder: None,
            help: None,
            suggestions: &[],
            validator: None,
        }
    }

    /// Sets the default value for this prompt.
    #[must_use]
    pub const fn default(mut self, default: &'a str) -> Self {
        self.default = Some(default);
        self
    }

    /// Sets the placeholder hint for this prompt.
    #[must_use]
    pub const fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    /// Sets the help message displayed beneath this prompt.
    #[must_use]
    pub const fn help(mut self, help: &'a str) -> Self {
        self.help = Some(help);
        self
    }

    /// Attaches fuzzy autocomplete suggestion candidates.
    #[must_use]
    pub const fn suggestions(mut self, suggestions: &'a [String]) -> Self {
        self.suggestions = suggestions;
        self
    }

    /// Attaches an input validator.
    #[must_use]
    pub const fn validator(mut self, validator: &'a ValidatorFn<'a>) -> Self {
        self.validator = Some(validator);
        self
    }
}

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

    /// Prompts for text with optional placeholder, help message, autocomplete suggestions, and
    /// inline validation with interactive retry.
    ///
    /// # Errors
    ///
    /// Returns an error on cancellation, I/O failure, missing non-interactive default, or when
    /// validation fails in non-interactive mode or after repeated interactive retries.
    fn text_with_options(&mut self, req: TextPrompt<'_>) -> Result<String> {
        if !self.is_interactive() {
            let value = self.text(req.label, req.default)?;
            if let Some(validate) = req.validator
                && let Err(msg) = validate(&value)
            {
                bail!("invalid value for `{}`: {msg}", req.label);
            }
            return Ok(value);
        }

        for _ in 0..MAX_VALIDATION_RETRIES {
            let value = self.text(req.label, req.default)?;
            match req.validator {
                Some(validate) => match validate(&value) {
                    Ok(()) => return Ok(value),
                    Err(msg) => self.print_note(&format!("Invalid input: {msg}")),
                },
                None => return Ok(value),
            }
        }
        bail!(
            "exceeded maximum validation retries ({MAX_VALIDATION_RETRIES}) for `{}`",
            req.label
        )
    }

    /// Prompts the user to pick one [`SelectItem`], returning its 0-based index.
    ///
    /// # Errors
    ///
    /// Returns an error if `items` is empty, `default_idx` is out of bounds, or input is invalid.
    fn select_items(
        &mut self,
        label: &str,
        items: &[SelectItem],
        default_idx: usize,
    ) -> Result<usize> {
        let rendered: Vec<String> = items.iter().map(ToString::to_string).collect();
        let refs: Vec<&str> = rendered.iter().map(String::as_str).collect();
        self.select(label, &refs, default_idx)
    }

    /// Displays an informational note during an interactive workflow.
    fn print_note(&mut self, _msg: &str) {}

    /// Displays a section heading during an interactive workflow.
    fn print_section(&mut self, _title: &str) {}

    /// Displays a pre-formatted block (for example a diff or preview) during an interactive
    /// workflow.
    fn print_block(&mut self, _text: &str) {}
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

    fn text_with_options(&mut self, req: TextPrompt<'_>) -> Result<String> {
        if !self.interactive {
            let value = self.text(req.label, req.default)?;
            if let Some(validate) = req.validator
                && let Err(msg) = validate(&value)
            {
                bail!("invalid value for `{}`: {msg}", req.label);
            }
            return Ok(value);
        }

        for _ in 0..MAX_VALIDATION_RETRIES {
            if let Some(def) = req.default {
                write!(self.writer, "{} [{def}]: ", req.label)?;
            } else {
                write!(self.writer, "{}: ", req.label)?;
            }
            self.writer.flush()?;

            let mut buf = String::new();
            let bytes = self.reader.read_line(&mut buf)?;
            let line = buf.trim().to_owned();

            let candidate = if line.is_empty() {
                if let Some(def) = req.default {
                    def.to_owned()
                } else if bytes == 0 {
                    bail!("a value is required for `{}`", req.label);
                } else {
                    let _ = writeln!(
                        self.writer,
                        "Error: a value is required for `{}`",
                        req.label
                    );
                    continue;
                }
            } else {
                line
            };

            match req.validator {
                Some(validate) => match validate(&candidate) {
                    Ok(()) => return Ok(candidate),
                    Err(msg) => {
                        let _ = writeln!(self.writer, "Error: {msg}");
                        if bytes == 0 {
                            bail!("invalid value for `{}`: {msg}", req.label);
                        }
                    }
                },
                None => return Ok(candidate),
            }
        }

        bail!(
            "exceeded maximum validation retries ({MAX_VALIDATION_RETRIES}) for `{}`",
            req.label
        )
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

    fn print_note(&mut self, msg: &str) {
        let _ = writeln!(self.writer, "{msg}");
    }

    fn print_section(&mut self, title: &str) {
        let _ = writeln!(self.writer, "\n{title}");
    }

    fn print_block(&mut self, text: &str) {
        let _ = write!(self.writer, "{text}");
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

/// Fuzzy tab-completer over a static list of suggestion strings.
#[derive(Debug, Clone)]
pub struct FuzzyCompleter {
    suggestions: Vec<String>,
}

impl FuzzyCompleter {
    /// Creates a new [`FuzzyCompleter`] from candidate strings.
    pub fn new(suggestions: Vec<String>) -> Self {
        Self { suggestions }
    }

    /// Ranks suggestions matching `input` by exact prefix, substring, then subsequence match.
    pub fn rank(&self, input: &str) -> Vec<String> {
        let needle = input.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.suggestions.clone();
        }

        let mut scored: Vec<(usize, usize, &String)> = self
            .suggestions
            .iter()
            .enumerate()
            .filter_map(|(idx, candidate)| {
                let score = fuzzy_score(&needle, &candidate.to_ascii_lowercase())?;
                Some((score, idx, candidate))
            })
            .collect();

        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .map(|(_, _, candidate)| candidate.clone())
            .collect()
    }
}

impl Autocomplete for FuzzyCompleter {
    fn get_suggestions(
        &mut self,
        input: &str,
    ) -> std::result::Result<Vec<String>, CustomUserError> {
        Ok(self.rank(input))
    }

    fn get_completion(
        &mut self,
        input: &str,
        highlighted_suggestion: Option<String>,
    ) -> std::result::Result<Replacement, CustomUserError> {
        if let Some(highlighted) = highlighted_suggestion {
            return Ok(Some(highlighted));
        }

        let matches = self.rank(input);
        let Some(first) = matches.first() else {
            return Ok(None);
        };

        if matches.len() == 1 {
            return Ok(Some(first.clone()));
        }

        let lcp = longest_common_prefix(&matches);
        if lcp.chars().count() > input.chars().count() {
            Ok(Some(lcp))
        } else {
            Ok(Some(first.clone()))
        }
    }
}

/// Lower score = better match.
fn fuzzy_score(needle: &str, haystack: &str) -> Option<usize> {
    if haystack == needle {
        return Some(0);
    }
    if haystack.starts_with(needle) {
        return Some(10 + (haystack.len() - needle.len()));
    }
    if let Some(pos) = haystack.find(needle) {
        return Some(100 + pos * 4 + (haystack.len() - needle.len()));
    }

    // Subsequence match.
    let mut needle_chars = needle.chars();
    let mut current = needle_chars.next()?;
    let mut first_match = None;
    let mut last_match = 0usize;
    let mut gaps = 0usize;

    for (idx, ch) in haystack.chars().enumerate() {
        if ch == current {
            if first_match.is_none() {
                first_match = Some(idx);
            } else {
                gaps += idx.saturating_sub(last_match + 1);
            }
            last_match = idx;
            match needle_chars.next() {
                Some(next) => current = next,
                None => {
                    return Some(1_000 + first_match.unwrap_or(0) * 8 + gaps * 4 + haystack.len());
                }
            }
        }
    }

    None
}

fn longest_common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for item in items.iter().skip(1) {
        let mut matched = 0;
        for (a, b) in prefix.iter().zip(item.chars()) {
            if a.eq_ignore_ascii_case(&b) {
                matched += 1;
            } else {
                break;
            }
        }
        prefix.truncate(matched);
        if prefix.is_empty() {
            break;
        }
    }
    prefix.into_iter().collect()
}

/// Rich interactive [`Prompter`] backed by [`inquire`] with Veyrheim brand styling.
#[derive(Debug, Clone, Copy)]
pub struct InquirePrompter {
    theme: Theme,
}

impl InquirePrompter {
    /// Creates a new `inquire`-backed prompter styled with `theme`.
    pub const fn new(theme: Theme) -> Self {
        Self { theme }
    }

    const fn console(self) -> Console {
        Console::new(self.theme, true)
    }
}

impl Prompter for InquirePrompter {
    fn is_interactive(&self) -> bool {
        true
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        let mut req = TextPrompt::new(label);
        if let Some(def) = default {
            req = req.default(def);
        }
        self.text_with_options(req)
    }

    fn text_with_options(&mut self, req: TextPrompt<'_>) -> Result<String> {
        let render_cfg = self.theme.inquire_render_config();

        for _ in 0..MAX_VALIDATION_RETRIES {
            let mut prompt = Text::new(req.label).with_render_config(render_cfg);
            if let Some(def) = req.default
                && !def.is_empty()
            {
                prompt = prompt.with_default(def);
            }
            if let Some(placeholder) = req.placeholder {
                prompt = prompt.with_placeholder(placeholder);
            }
            if let Some(help) = req.help {
                prompt = prompt.with_help_message(help);
            }
            if !req.suggestions.is_empty() {
                prompt = prompt.with_autocomplete(FuzzyCompleter::new(req.suggestions.to_vec()));
            }

            let answer = map_inquire_error(prompt.prompt())?;
            let trimmed = answer.trim().to_owned();
            if trimmed.is_empty() && req.default.is_none() {
                let msg = format!("a value is required for `{}`", req.label);
                eprint!("{}", self.console().render_error(&msg));
                continue;
            }

            match req.validator {
                Some(validate) => match validate(&trimmed) {
                    Ok(()) => return Ok(trimmed),
                    Err(msg) => {
                        eprint!("{}", self.console().render_error(&msg));
                    }
                },
                None => return Ok(trimmed),
            }
        }

        bail!(
            "exceeded maximum validation retries ({MAX_VALIDATION_RETRIES}) for `{}`",
            req.label
        )
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        let render_cfg = self.theme.inquire_render_config();
        let prompt = Confirm::new(label)
            .with_default(default)
            .with_render_config(render_cfg);
        map_inquire_error(prompt.prompt())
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

        let indexed: Vec<IndexedChoice> = choices
            .iter()
            .enumerate()
            .map(|(index, &text)| IndexedChoice {
                index,
                display: text.to_owned(),
            })
            .collect();

        let render_cfg = self.theme.inquire_render_config();
        let prompt = Select::new(label, indexed)
            .with_starting_cursor(default_idx)
            .with_render_config(render_cfg);
        let picked = map_inquire_error(prompt.prompt())?;
        Ok(picked.index)
    }

    fn select_items(
        &mut self,
        label: &str,
        items: &[SelectItem],
        default_idx: usize,
    ) -> Result<usize> {
        if items.is_empty() {
            bail!("cannot select from an empty choice list for `{label}`");
        }
        if default_idx >= items.len() {
            bail!(
                "default index {default_idx} is out of bounds for `{label}` ({} choices)",
                items.len()
            );
        }

        let max_label_width = items
            .iter()
            .map(|item| item.label.chars().count())
            .max()
            .unwrap_or(0)
            .min(28);
        let indexed: Vec<IndexedChoice> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let display = match &item.description {
                    Some(desc) if !desc.is_empty() => {
                        let pad = max_label_width.saturating_sub(item.label.chars().count());
                        format!("{}{}  {desc}", item.label, " ".repeat(pad))
                    }
                    _ => item.label.clone(),
                };
                IndexedChoice { index, display }
            })
            .collect();

        let render_cfg = self.theme.inquire_render_config();
        let prompt = Select::new(label, indexed)
            .with_starting_cursor(default_idx)
            .with_page_size(items.len().clamp(1, 20))
            .with_render_config(render_cfg);
        let picked = map_inquire_error(prompt.prompt())?;
        Ok(picked.index)
    }

    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>> {
        if choices.is_empty() {
            return Ok(Vec::new());
        }

        let indexed: Vec<IndexedChoice> = choices
            .iter()
            .enumerate()
            .map(|(index, &text)| IndexedChoice {
                index,
                display: text.to_owned(),
            })
            .collect();
        let valid_defaults: Vec<usize> = defaults
            .iter()
            .copied()
            .filter(|&i| i < choices.len())
            .collect();

        let render_cfg = self.theme.inquire_render_config();
        let prompt = MultiSelect::new(label, indexed)
            .with_default(&valid_defaults)
            .with_render_config(render_cfg);
        let picked = map_inquire_error(prompt.prompt())?;
        Ok(picked.into_iter().map(|c| c.index).collect())
    }

    fn print_note(&mut self, msg: &str) {
        eprint!("{}", self.console().render_note(msg));
    }

    fn print_section(&mut self, title: &str) {
        eprint!("\n{}", self.console().render_section(title));
    }

    fn print_block(&mut self, text: &str) {
        eprint!("{text}");
    }
}

#[derive(Debug, Clone)]
struct IndexedChoice {
    index: usize,
    display: String,
}

impl fmt::Display for IndexedChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display)
    }
}

fn map_inquire_error<T>(res: std::result::Result<T, InquireError>) -> Result<T> {
    match res {
        Ok(val) => Ok(val),
        Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => {
            Err(anyhow::Error::new(PromptCancelled))
        }
        Err(err) => Err(anyhow::Error::new(err)),
    }
}

/// Terminal-backed [`Prompter`] that auto-detects TTY interactivity.
///
/// Uses [`InquirePrompter`] when attached to a TTY and falls back to [`NonInteractivePrompter`]
/// when piped or when `--no-interaction` is active.
pub struct TerminalPrompter {
    interactive: bool,
    theme: Theme,
}

impl TerminalPrompter {
    /// Detects whether stdin and stdout are attached to a terminal unless `no_interaction` is set.
    pub fn detect(no_interaction: bool) -> Self {
        Self::detect_with_theme(no_interaction, Theme::detect(ColorMode::Auto))
    }

    /// Detects TTY interactivity using an explicit [`Theme`] for `inquire` prompts.
    pub fn detect_with_theme(no_interaction: bool, theme: Theme) -> Self {
        let interactive =
            !no_interaction && io::stdin().is_terminal() && io::stdout().is_terminal();
        Self { interactive, theme }
    }
}

impl Prompter for TerminalPrompter {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        if self.interactive {
            InquirePrompter::new(self.theme).text(label, default)
        } else {
            NonInteractivePrompter.text(label, default)
        }
    }

    fn text_with_options(&mut self, req: TextPrompt<'_>) -> Result<String> {
        if self.interactive {
            InquirePrompter::new(self.theme).text_with_options(req)
        } else {
            NonInteractivePrompter.text_with_options(req)
        }
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        if self.interactive {
            InquirePrompter::new(self.theme).confirm(label, default)
        } else {
            NonInteractivePrompter.confirm(label, default)
        }
    }

    fn select(&mut self, label: &str, choices: &[&str], default_idx: usize) -> Result<usize> {
        if self.interactive {
            InquirePrompter::new(self.theme).select(label, choices, default_idx)
        } else {
            NonInteractivePrompter.select(label, choices, default_idx)
        }
    }

    fn select_items(
        &mut self,
        label: &str,
        items: &[SelectItem],
        default_idx: usize,
    ) -> Result<usize> {
        if self.interactive {
            InquirePrompter::new(self.theme).select_items(label, items, default_idx)
        } else {
            NonInteractivePrompter.select_items(label, items, default_idx)
        }
    }

    fn multi_select(
        &mut self,
        label: &str,
        choices: &[&str],
        defaults: &[usize],
    ) -> Result<Vec<usize>> {
        if self.interactive {
            InquirePrompter::new(self.theme).multi_select(label, choices, defaults)
        } else {
            NonInteractivePrompter.multi_select(label, choices, defaults)
        }
    }

    fn print_note(&mut self, msg: &str) {
        if self.interactive {
            InquirePrompter::new(self.theme).print_note(msg);
        }
    }

    fn print_section(&mut self, title: &str) {
        if self.interactive {
            InquirePrompter::new(self.theme).print_section(title);
        }
    }

    fn print_block(&mut self, text: &str) {
        if self.interactive {
            InquirePrompter::new(self.theme).print_block(text);
        }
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

    #[test]
    fn io_prompter_retries_on_validation_error() {
        let input = Cursor::new("123bad\nValidBook\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);

        let validator = |value: &str| {
            if value.chars().next().is_some_and(char::is_alphabetic) {
                Ok(())
            } else {
                Err("must start with a letter".to_owned())
            }
        };

        let answer = prompter
            .text_with_options(
                TextPrompt::new("Resource name")
                    .placeholder("Book")
                    .help("PascalCase resource name")
                    .validator(&validator),
            )
            .unwrap();

        assert_eq!(answer, "ValidBook");
        let out_str = String::from_utf8(output).unwrap();
        assert!(out_str.contains("Error: must start with a letter"));
    }

    #[test]
    fn select_items_works_interactively_and_non_interactively() {
        let items = [
            SelectItem::new("uuid", "Time-ordered UUID v7"),
            SelectItem::labeled("i64", "64-bit integer", Some("Auto-increment".to_owned())),
        ];
        assert_eq!(items[0].to_string(), "uuid — Time-ordered UUID v7");
        assert_eq!(items[1].to_string(), "64-bit integer — Auto-increment");

        let mut non_int = NonInteractivePrompter;
        assert_eq!(non_int.select_items("ID type", &items, 1).unwrap(), 1);

        let input = Cursor::new("2\n");
        let mut output = Vec::new();
        let mut io_prompter = IoPrompter::new(input, &mut output, true);
        assert_eq!(io_prompter.select_items("ID type", &items, 0).unwrap(), 1);
    }

    #[test]
    fn fuzzy_completer_ranks_and_completes_prefixes() {
        let mut completer = FuzzyCompleter::new(vec![
            "Book".to_owned(),
            "BookStatus".to_owned(),
            "Author".to_owned(),
            "FeaturedQuote".to_owned(),
        ]);

        let ranked = completer.get_suggestions("book").unwrap();
        assert_eq!(ranked, vec!["Book", "BookStatus"]);

        let subseq = completer.get_suggestions("fq").unwrap();
        assert_eq!(subseq, vec!["FeaturedQuote"]);

        // Highlighted suggestion wins immediately.
        assert_eq!(
            completer
                .get_completion("b", Some("BookStatus".to_owned()))
                .unwrap(),
            Some("BookStatus".to_owned())
        );

        // Longest common prefix between Book and BookStatus is "Book".
        assert_eq!(
            completer.get_completion("bo", None).unwrap(),
            Some("Book".to_owned())
        );

        // Single match returns full candidate.
        assert_eq!(
            completer.get_completion("au", None).unwrap(),
            Some("Author".to_owned())
        );

        assert_eq!(completer.rank("   ").len(), 4);

        assert_eq!(completer.get_completion("zzz", None).unwrap(), None);

        let sub = completer.rank("ook");
        assert_eq!(sub, vec!["Book", "BookStatus"]);
        assert_eq!(
            completer.get_completion("ook", None).unwrap(),
            Some("Book".to_owned())
        );
        assert_eq!(longest_common_prefix(&[]), "");
    }

    #[test]
    fn io_prompter_handles_confirm_select_multi_select_and_errors() {
        let input = Cursor::new("\nno\nmaybe\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);
        assert!(prompter.confirm("Proceed?", true).unwrap());
        assert!(!prompter.confirm("Proceed?", true).unwrap());
        let err = prompter.confirm("Proceed?", false).unwrap_err();
        assert!(err.to_string().contains("invalid confirmation"));

        let input = Cursor::new("\nbeta\n9\nghost\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);
        assert!(prompter.select("Empty", &[], 0).is_err());
        assert!(prompter.select("OOB", &["alpha"], 2).is_err());
        assert_eq!(prompter.select("Pick", &["alpha", "beta"], 0).unwrap(), 0);
        assert_eq!(prompter.select("Pick", &["alpha", "beta"], 0).unwrap(), 1);
        assert!(prompter.select("Pick", &["alpha", "beta"], 0).is_err());
        assert!(prompter.select("Pick", &["alpha", "beta"], 0).is_err());

        let input = Cursor::new("\nnone\n1,1,beta\n99\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);
        assert_eq!(
            prompter
                .multi_select("Ops", &["alpha", "beta"], &[1])
                .unwrap(),
            vec![1]
        );
        assert_eq!(
            prompter
                .multi_select("Ops", &["alpha", "beta"], &[0, 1])
                .unwrap(),
            Vec::<usize>::new()
        );
        assert_eq!(
            prompter
                .multi_select("Ops", &["alpha", "beta"], &[])
                .unwrap(),
            vec![0, 1]
        );
        assert!(
            prompter
                .multi_select("Ops", &["alpha", "beta"], &[])
                .is_err()
        );

        let input = Cursor::new("\n");
        let mut output = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut output, true);
        assert!(prompter.text("Required", None).is_err());
        prompter.print_note("note-line");
        prompter.print_section("sec-title");
        prompter.print_block("block-body");
        let rendered = String::from_utf8(output).unwrap();
        assert!(rendered.contains("note-line"));
        assert!(rendered.contains("sec-title"));
        assert!(rendered.contains("block-body"));
    }

    #[test]
    fn non_interactive_and_terminal_prompter_defaults_and_errors() {
        let mut non_int = NonInteractivePrompter;
        assert!(!non_int.confirm("Continue?", false).unwrap());
        assert!(non_int.select("Empty", &[], 0).is_err());
        assert!(non_int.select("OOB", &["a"], 1).is_err());
        assert_eq!(
            non_int.multi_select("Multi", &["a", "b"], &[0, 5]).unwrap(),
            vec![0]
        );

        let validator = |v: &str| {
            if v == "ok" {
                Ok(())
            } else {
                Err("must be ok".to_owned())
            }
        };
        assert_eq!(
            non_int
                .text_with_options(TextPrompt::new("Field").default("ok").validator(&validator))
                .unwrap(),
            "ok"
        );
        assert!(
            non_int
                .text_with_options(
                    TextPrompt::new("Field")
                        .default("bad")
                        .validator(&validator)
                )
                .is_err()
        );

        let mut term = TerminalPrompter::detect_with_theme(true, Theme::plain());
        assert!(!term.is_interactive());
        assert_eq!(term.text("Name", Some("Book")).unwrap(), "Book");
        assert_eq!(
            term.text_with_options(TextPrompt::new("Name").default("Book"))
                .unwrap(),
            "Book"
        );
        assert!(term.confirm("Ok?", true).unwrap());
        assert_eq!(term.select("Pick", &["a", "b"], 1).unwrap(), 1);
        let items = [SelectItem::new("a", ""), SelectItem::new("b", "desc")];
        assert_eq!(items[0].to_string(), "a");
        assert_eq!(term.select_items("Pick", &items, 0).unwrap(), 0);
        assert_eq!(
            term.multi_select("Multi", &["a", "b"], &[1]).unwrap(),
            vec![1]
        );
        term.print_note("ignored");
        term.print_section("ignored");
        term.print_block("ignored");

        assert_eq!(PromptCancelled.to_string(), "prompt cancelled by user");
        let canceled: Result<()> = map_inquire_error(Err(InquireError::OperationCanceled));
        assert!(canceled.unwrap_err().is::<PromptCancelled>());
        let interrupted: Result<()> = map_inquire_error(Err(InquireError::OperationInterrupted));
        assert!(interrupted.unwrap_err().is::<PromptCancelled>());
    }
}

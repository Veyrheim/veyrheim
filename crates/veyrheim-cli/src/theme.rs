//! Veyrheim brand color palette, terminal color detection, and styling helpers.
//!
//! Palette values match the canonical dark-terminal tokens in `brand/tokens.json`
//! ("Nordic Fjord & Forged Bronze").

use std::io::IsTerminal;

use anyhow::{Result, bail};
use clap::builder::styling::{AnsiColor, Effects, RgbColor, Styles};
use inquire::ui::{Attributes, Color as InquireColor, RenderConfig, StyleSheet, Styled};
use owo_colors::OwoColorize;

/// Forged Bronze accent (`#DFA852`, `color.primitive.bronze.400`).
pub const BRONZE: (u8, u8, u8) = (223, 168, 82);
/// Deep Forged Bronze (`#C8923E`, `color.primitive.bronze.500`).
pub const BRONZE_DEEP: (u8, u8, u8) = (200, 146, 62);
/// Status Pine (`#6AD1A3`, `color.primitive.status.pine-dark`).
pub const PINE: (u8, u8, u8) = (106, 209, 163);
/// Status Glacier (`#7AC0F8`, `color.primitive.status.glacier-dark`).
pub const GLACIER: (u8, u8, u8) = (122, 192, 248);
/// Status Amber (`#E8B154`, `color.primitive.status.amber-dark`).
pub const AMBER: (u8, u8, u8) = (232, 177, 84);
/// Status Ember (`#F07878`, `color.primitive.status.ember-dark`).
pub const EMBER: (u8, u8, u8) = (240, 120, 120);
/// Neutral Ice (`#A3B6C9`, `color.primitive.neutral.ice-300`).
pub const ICE: (u8, u8, u8) = (163, 182, 201);
/// Neutral Slate (`#7C92A8`, `color.primitive.neutral.slate-400`).
pub const SLATE: (u8, u8, u8) = (124, 146, 168);

/// Controls whether ANSI color styling is emitted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ColorMode {
    /// Automatically detect TTY and `NO_COLOR` / `CLICOLOR` / `CLICOLOR_FORCE`.
    #[default]
    Auto,
    /// Always emit ANSI color sequences.
    Always,
    /// Never emit ANSI color sequences.
    Never,
}

impl ColorMode {
    /// Parses a color mode string (`"auto"`, `"always"`, or `"never"`).
    ///
    /// # Errors
    ///
    /// Returns an error if `value` is not a recognized color mode.
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "always" | "yes" | "true" | "1" => Ok(Self::Always),
            "never" | "no" | "false" | "0" => Ok(Self::Never),
            other => {
                bail!("unsupported color mode `{other}` (expected `auto`, `always`, or `never`)")
            }
        }
    }
}

/// Brand-aware terminal styling helper.
///
/// When disabled ([`Theme::plain`]), every styling method returns plain text without ANSI escapes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    enabled: bool,
}

impl Theme {
    /// Returns a plain theme that emits zero ANSI escape sequences.
    pub const fn plain() -> Self {
        Self { enabled: false }
    }

    /// Returns a colored theme that always emits Veyrheim brand ANSI styling.
    pub const fn colored() -> Self {
        Self { enabled: true }
    }

    /// Detects whether stdout should use ANSI styling for the requested [`ColorMode`].
    pub fn detect(mode: ColorMode) -> Self {
        Self {
            enabled: should_enable_color(mode, std::io::stdout().is_terminal()),
        }
    }

    /// Detects whether stderr should use ANSI styling for the requested [`ColorMode`].
    pub fn detect_stderr(mode: ColorMode) -> Self {
        Self {
            enabled: should_enable_color(mode, std::io::stderr().is_terminal()),
        }
    }

    /// Returns `true` when ANSI color styling is enabled.
    pub const fn is_enabled(self) -> bool {
        self.enabled
    }

    /// Styles text in the primary Forged Bronze accent color.
    pub fn accent(self, text: &str) -> String {
        self.rgb(text, BRONZE)
    }

    /// Styles a section or banner heading in bold Forged Bronze.
    pub fn heading(self, text: &str) -> String {
        self.rgb_bold(text, BRONZE)
    }

    /// Styles a CLI command name in Pine.
    pub fn command(self, text: &str) -> String {
        self.rgb(text, PINE)
    }

    /// Styles a filesystem path or URI path in Glacier.
    pub fn path(self, text: &str) -> String {
        self.rgb(text, GLACIER)
    }

    /// Highlights `{param}` URI template parameters in Forged Bronze and static segments in Glacier.
    pub fn highlight_route_path(self, path: &str) -> String {
        if !self.enabled {
            return path.to_owned();
        }
        let mut out = String::with_capacity(path.len() + 32);
        let mut rest = path;
        while let Some(open) = rest.find('{') {
            if open > 0 {
                out.push_str(&self.rgb(&rest[..open], GLACIER));
            }
            let after_open = &rest[open..];
            if let Some(close) = after_open.find('}') {
                let param = &after_open[..=close];
                out.push_str(&self.rgb_bold(param, BRONZE));
                rest = &after_open[close + 1..];
            } else {
                out.push_str(&self.rgb(after_open, GLACIER));
                rest = "";
                break;
            }
        }
        if !rest.is_empty() {
            out.push_str(&self.rgb(rest, GLACIER));
        }
        out
    }

    /// Styles text in status Pine.
    pub fn success(self, text: &str) -> String {
        self.rgb(text, PINE)
    }

    /// Styles text in bold status Pine.
    pub fn success_bold(self, text: &str) -> String {
        self.rgb_bold(text, PINE)
    }

    /// Styles text in status Amber.
    pub fn warning(self, text: &str) -> String {
        self.rgb(text, AMBER)
    }

    /// Styles text in bold status Amber.
    pub fn warning_bold(self, text: &str) -> String {
        self.rgb_bold(text, AMBER)
    }

    /// Styles text in status Ember.
    pub fn error(self, text: &str) -> String {
        self.rgb(text, EMBER)
    }

    /// Styles text in bold status Ember.
    pub fn error_bold(self, text: &str) -> String {
        self.rgb_bold(text, EMBER)
    }

    /// Styles informational text in status Glacier.
    pub fn info(self, text: &str) -> String {
        self.rgb(text, GLACIER)
    }

    /// Styles secondary or dimmed text in Slate.
    pub fn muted(self, text: &str) -> String {
        self.rgb(text, SLATE)
    }

    /// Styles text in bold using the terminal default foreground.
    pub fn bold(self, text: &str) -> String {
        if !self.enabled {
            return text.to_owned();
        }
        format!("{}", text.bold())
    }

    /// Styles inline code snippets in Ice.
    pub fn code(self, text: &str) -> String {
        self.rgb(text, ICE)
    }

    /// Styles an HTTP verb using Veyrheim status colors (`GET` pine, `POST` glacier,
    /// `PUT`/`PATCH` amber, `DELETE` ember).
    pub fn http_method(self, method: &str) -> String {
        if !self.enabled {
            return method.to_owned();
        }
        match method.trim().to_ascii_uppercase().as_str() {
            "GET" | "HEAD" => self.rgb_bold(method, PINE),
            "POST" => self.rgb_bold(method, GLACIER),
            "PUT" | "PATCH" => self.rgb_bold(method, AMBER),
            "DELETE" => self.rgb_bold(method, EMBER),
            _ => self.rgb_bold(method, ICE),
        }
    }

    /// Styles a status badge (`PASS`/`applied`/`CREATE`/`OK` pine, `WARN`/`pending`/`MODIFY`
    /// amber, `FAIL`/`mismatch`/`missing`/`DELETE`/`ERROR` ember).
    pub fn status_badge(self, status: &str) -> String {
        if !self.enabled {
            return status.to_owned();
        }
        match status.trim().to_ascii_uppercase().as_str() {
            "PASS" | "APPLIED" | "CREATE" | "CREATED" | "OK" | "UP" | "VALID" => {
                self.rgb_bold(status, PINE)
            }
            "WARN" | "WARNING" | "PENDING" | "MODIFY" | "MODIFIED" | "SKIP" | "SKIPPED" => {
                self.rgb_bold(status, AMBER)
            }
            "FAIL" | "FAILED" | "MISMATCH" | "MISSING" | "DELETE" | "DELETED" | "ERROR" => {
                self.rgb_bold(status, EMBER)
            }
            _ => self.rgb(status, ICE),
        }
    }

    /// Applies lightweight syntax highlighting to SQL statements (comments in Slate, keywords in
    /// Glacier, string literals in Pine).
    pub fn highlight_sql(self, sql: &str) -> String {
        if !self.enabled {
            return sql.to_owned();
        }
        let mut out = String::with_capacity(sql.len() + 64);
        for (line_idx, line) in sql.split_inclusive('\n').enumerate() {
            let _ = line_idx;
            let (body, newline) = line
                .strip_suffix('\n')
                .map_or((line, ""), |stripped| (stripped, "\n"));
            if body.trim_start().starts_with("--") {
                out.push_str(&self.muted(body));
            } else {
                let (code_part, comment_part) = split_sql_line_comment(body);
                out.push_str(&self.highlight_sql_code(code_part));
                if let Some(comment) = comment_part {
                    out.push_str(&self.muted(comment));
                }
            }
            out.push_str(newline);
        }
        out
    }

    /// Builds an [`inquire::ui::RenderConfig`] styled with the Veyrheim brand palette.
    ///
    /// Returns [`RenderConfig::empty`] when color output is disabled.
    pub fn inquire_render_config(self) -> RenderConfig<'static> {
        if !self.enabled {
            return RenderConfig::empty();
        }

        let bronze = InquireColor::rgb(BRONZE.0, BRONZE.1, BRONZE.2);
        let pine = InquireColor::rgb(PINE.0, PINE.1, PINE.2);
        let glacier = InquireColor::rgb(GLACIER.0, GLACIER.1, GLACIER.2);
        let ember = InquireColor::rgb(EMBER.0, EMBER.1, EMBER.2);
        let ice = InquireColor::rgb(ICE.0, ICE.1, ICE.2);
        let slate = InquireColor::rgb(SLATE.0, SLATE.1, SLATE.2);

        let mut cfg = RenderConfig::default();
        cfg.prompt_prefix = Styled::new("◆").with_fg(bronze);
        cfg.answered_prompt_prefix = Styled::new("✓").with_fg(pine);
        cfg.highlighted_option_prefix = Styled::new("▸").with_fg(bronze);
        cfg.scroll_up_prefix = Styled::new("▲").with_fg(slate);
        cfg.scroll_down_prefix = Styled::new("▼").with_fg(slate);
        cfg.selected_checkbox = Styled::new("[✓]").with_fg(pine);
        cfg.unselected_checkbox = Styled::new("[ ]").with_fg(slate);
        cfg.error_message = cfg
            .error_message
            .with_prefix(Styled::new("✗").with_fg(ember))
            .with_message(StyleSheet::new().with_fg(ember));
        cfg.prompt = StyleSheet::new().with_attr(Attributes::BOLD);
        cfg.answer = StyleSheet::new().with_fg(pine).with_attr(Attributes::BOLD);
        cfg.default_value = StyleSheet::new().with_fg(glacier);
        cfg.placeholder = StyleSheet::new().with_fg(slate);
        cfg.help_message = StyleSheet::new().with_fg(slate);
        cfg.selected_option = Some(
            StyleSheet::new()
                .with_fg(bronze)
                .with_attr(Attributes::BOLD),
        );
        cfg.option = StyleSheet::new().with_fg(ice);
        cfg.canceled_prompt_indicator = Styled::new("<cancelled>").with_fg(ember);
        cfg
    }

    fn rgb(self, text: &str, (r, g, b): (u8, u8, u8)) -> String {
        if !self.enabled {
            return text.to_owned();
        }
        format!("{}", text.truecolor(r, g, b))
    }

    fn rgb_bold(self, text: &str, (r, g, b): (u8, u8, u8)) -> String {
        if !self.enabled {
            return text.to_owned();
        }
        format!("{}", text.truecolor(r, g, b).bold())
    }

    fn highlight_sql_code(self, code: &str) -> String {
        let mut out = String::with_capacity(code.len() + 32);
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\'' {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\'' {
                        i += 1;
                        if i < bytes.len() && bytes[i] == b'\'' {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                out.push_str(&self.success(&code[start..i]));
            } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[start..i];
                if is_sql_keyword(word) {
                    out.push_str(&self.rgb_bold(word, GLACIER));
                } else {
                    out.push_str(word);
                }
            } else {
                let ch = code[i..].chars().next().unwrap_or(' ');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }
}

/// Returns [`clap::builder::styling::Styles`] configured with the Veyrheim brand palette.
pub fn clap_styles() -> Styles {
    let bronze = RgbColor(BRONZE.0, BRONZE.1, BRONZE.2);
    let glacier = RgbColor(GLACIER.0, GLACIER.1, GLACIER.2);
    let ember = RgbColor(EMBER.0, EMBER.1, EMBER.2);
    let pine = RgbColor(PINE.0, PINE.1, PINE.2);

    Styles::styled()
        .header(bronze.on_default() | Effects::BOLD)
        .usage(glacier.on_default() | Effects::BOLD)
        .literal(bronze.on_default() | Effects::BOLD)
        .placeholder(glacier.on_default())
        .valid(pine.on_default() | Effects::BOLD)
        .invalid(ember.on_default() | Effects::BOLD)
        .error(ember.on_default() | Effects::BOLD)
        .context(AnsiColor::White.on_default() | Effects::DIMMED)
}

fn should_enable_color(mode: ColorMode, is_tty: bool) -> bool {
    match mode {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => {
            if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
                return false;
            }
            if std::env::var("CLICOLOR").ok().as_deref() == Some("0") {
                return false;
            }
            if std::env::var("CLICOLOR_FORCE").is_ok_and(|v| !v.is_empty() && v != "0") {
                return true;
            }
            is_tty
        }
    }
}

fn split_sql_line_comment(line: &str) -> (&str, Option<&str>) {
    let bytes = line.as_bytes();
    let mut in_single_quote = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            in_single_quote = !in_single_quote;
        } else if !in_single_quote
            && i + 1 < bytes.len()
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
        {
            return (&line[..i], Some(&line[i..]));
        }
        i += 1;
    }
    (line, None)
}

fn is_sql_keyword(word: &str) -> bool {
    matches!(
        word.to_ascii_uppercase().as_str(),
        "ADD"
            | "ALTER"
            | "AND"
            | "AS"
            | "ASC"
            | "BEGIN"
            | "BY"
            | "CASCADE"
            | "CHECK"
            | "COLUMN"
            | "COMMIT"
            | "CONSTRAINT"
            | "CREATE"
            | "DEFAULT"
            | "DELETE"
            | "DESC"
            | "DISTINCT"
            | "DROP"
            | "EXISTS"
            | "FOREIGN"
            | "FROM"
            | "GROUP"
            | "HAVING"
            | "IF"
            | "IN"
            | "INDEX"
            | "INNER"
            | "INSERT"
            | "INTO"
            | "IS"
            | "JOIN"
            | "KEY"
            | "LEFT"
            | "LIMIT"
            | "NOT"
            | "NULL"
            | "OFFSET"
            | "ON"
            | "OR"
            | "ORDER"
            | "OUTER"
            | "PRIMARY"
            | "REFERENCES"
            | "RENAME"
            | "RIGHT"
            | "ROLLBACK"
            | "SELECT"
            | "SET"
            | "TABLE"
            | "TO"
            | "TRANSACTION"
            | "UNIQUE"
            | "UPDATE"
            | "VALUES"
            | "WHERE"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_color_modes() {
        assert_eq!(ColorMode::parse("auto").unwrap(), ColorMode::Auto);
        assert_eq!(ColorMode::parse("ALWAYS").unwrap(), ColorMode::Always);
        assert_eq!(ColorMode::parse("never").unwrap(), ColorMode::Never);
        assert!(ColorMode::parse("rainbow").is_err());
    }

    #[test]
    fn plain_theme_emits_zero_ansi_escapes() {
        let theme = Theme::plain();
        assert!(!theme.is_enabled());

        let samples = [
            theme.accent("hello"),
            theme.heading("Section"),
            theme.command("make:resource"),
            theme.path("/api/books"),
            theme.highlight_route_path("/api/authors/{author_id}/books/{id}"),
            theme.success("ok"),
            theme.success_bold("ok"),
            theme.warning("warn"),
            theme.warning_bold("warn"),
            theme.error("err"),
            theme.error_bold("err"),
            theme.info("info"),
            theme.muted("muted"),
            theme.bold("bold"),
            theme.code("Book"),
            theme.http_method("GET"),
            theme.http_method("POST"),
            theme.http_method("PATCH"),
            theme.http_method("DELETE"),
            theme.status_badge("PASS"),
            theme.status_badge("pending"),
            theme.status_badge("FAIL"),
            theme.highlight_sql("-- comment\nSELECT * FROM books WHERE id = '1';"),
        ];

        for rendered in samples {
            assert!(
                !rendered.contains('\x1b'),
                "plain theme emitted ANSI escape in `{rendered:?}`"
            );
        }
    }

    #[test]
    fn colored_theme_emits_ansi_escapes() {
        let theme = Theme::colored();
        assert!(theme.is_enabled());

        assert!(theme.accent("hello").contains('\x1b'));
        assert!(theme.heading("Section").contains('\x1b'));
        assert!(theme.command("make:resource").contains('\x1b'));
        assert!(theme.path("/api/books").contains('\x1b'));
        assert!(theme.success("ok").contains('\x1b'));
        assert!(theme.warning("warn").contains('\x1b'));
        assert!(theme.error("err").contains('\x1b'));
        assert!(theme.muted("muted").contains('\x1b'));
        assert!(theme.bold("bold").contains('\x1b'));
        assert!(theme.code("Book").contains('\x1b'));
    }

    #[test]
    fn highlights_route_parameters() {
        let plain = Theme::plain().highlight_route_path("/api/books/{id}");
        assert_eq!(plain, "/api/books/{id}");

        let colored = Theme::colored().highlight_route_path("/api/books/{id}/reviews/{review_id}");
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("{id}"));
        assert!(colored.contains("{review_id}"));
    }

    #[test]
    fn styles_http_methods_and_status_badges() {
        let theme = Theme::colored();
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
            let styled = theme.http_method(method);
            assert!(styled.contains('\x1b'));
            assert!(styled.contains(method));
        }

        for badge in [
            "PASS", "applied", "CREATE", "OK", "WARN", "pending", "MODIFY", "FAIL", "mismatch",
            "missing", "DELETE", "ERROR",
        ] {
            let styled = theme.status_badge(badge);
            assert!(styled.contains('\x1b'));
            assert!(styled.contains(badge));
        }
    }

    #[test]
    fn highlights_sql_keywords_and_comments() {
        let sql = "-- create table\nCREATE TABLE books (id TEXT NOT NULL);\n";
        let colored = Theme::colored().highlight_sql(sql);
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("CREATE"));
        assert!(colored.contains("-- create table"));
    }

    #[test]
    fn builds_clap_and_inquire_configs() {
        let _styles = clap_styles();
        let _colored_cfg = Theme::colored().inquire_render_config();
        let _plain_cfg = Theme::plain().inquire_render_config();
    }
}

//! Terminal formatting utilities for tables, key-value panels, grouped command lists,
//! and human-readable byte sizes.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use comfy_table::{
    Attribute, Cell, Color, ContentArrangement, LineStyle, Table as ComfyTable, TableStyle,
    presets::UTF8_FULL,
};

use crate::theme::{BRONZE, Theme};

/// Supported output formats for CLI inspection and debug commands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// Human-readable aligned table or panel output.
    #[default]
    Table,
    /// Machine-readable JSON output.
    Json,
}

impl OutputFormat {
    /// Parses a format name (`"table"`, `"txt"`, `"text"`, or `"json"`).
    ///
    /// # Errors
    ///
    /// Returns an error if `value` is not a recognized output format.
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "table" | "txt" | "text" => Ok(Self::Table),
            "json" => Ok(Self::Json),
            other => bail!("unsupported output format `{other}` (expected `table` or `json`)"),
        }
    }
}

const UTF8_FULL_ROUNDED: TableStyle = UTF8_FULL
    .top_border(LineStyle::new('╭', '─', '┬', '╮'))
    .bottom_border(LineStyle::new('╰', '─', '┴', '╯'));

/// Simple aligned plain-text table builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// Creates a new table with the given column headers.
    pub fn new<I, S>(headers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            headers: headers.into_iter().map(Into::into).collect(),
            rows: Vec::new(),
        }
    }

    /// Appends a row of cell values to the table.
    pub fn add_row<I, S>(&mut self, row: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.rows.push(row.into_iter().map(Into::into).collect());
    }

    /// Returns `true` if no data rows have been added.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Returns the number of data rows in the table.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Renders the table with aligned columns and a header separator line.
    pub fn render(&self) -> String {
        let col_count = self
            .headers
            .len()
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0));
        if col_count == 0 {
            return String::new();
        }

        let mut widths = vec![0usize; col_count];
        for (idx, header) in self.headers.iter().enumerate() {
            widths[idx] = widths[idx].max(header.chars().count());
        }
        for row in &self.rows {
            for (idx, cell) in row.iter().enumerate() {
                widths[idx] = widths[idx].max(cell.chars().count());
            }
        }

        let mut out = String::new();

        if !self.headers.is_empty() {
            write_padded_row(&mut out, &self.headers, &widths);
            let sep: Vec<String> = widths.iter().map(|&w| "-".repeat(w.max(1))).collect();
            let _ = writeln!(out, "{}", sep.join("  "));
        }

        for row in &self.rows {
            write_padded_row(&mut out, row, &widths);
        }

        out
    }

    /// Renders the table with UTF-8 box-drawing borders and Veyrheim bronze bold headers when
    /// `theme.is_enabled()`, or delegates to [`Self::render`] when color is disabled.
    pub fn render_styled(&self, theme: Theme) -> String {
        if !theme.is_enabled() {
            return self.render();
        }
        let col_count = self
            .headers
            .len()
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0));
        if col_count == 0 {
            return String::new();
        }

        let mut table = ComfyTable::new();
        table
            .load_style(UTF8_FULL_ROUNDED)
            .set_content_arrangement(ContentArrangement::Dynamic)
            .enforce_styling();

        if !self.headers.is_empty() {
            let header_cells: Vec<Cell> = self
                .headers
                .iter()
                .map(|h| {
                    Cell::new(h)
                        .fg(Color::Rgb {
                            r: BRONZE.0,
                            g: BRONZE.1,
                            b: BRONZE.2,
                        })
                        .add_attribute(Attribute::Bold)
                })
                .collect();
            table.set_header(header_cells);
        }

        for row in &self.rows {
            let cells: Vec<Cell> = row.iter().map(Cell::new).collect();
            table.add_row(cells);
        }

        let mut rendered = table.to_string();
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
}

fn write_padded_row(out: &mut String, cells: &[String], widths: &[usize]) {
    let last_idx = widths.len().saturating_sub(1);
    for (idx, &width) in widths.iter().enumerate() {
        let cell = cells.get(idx).map_or("", String::as_str);
        if idx < last_idx {
            let pad = width.saturating_sub(cell.chars().count());
            let _ = write!(out, "{cell}{}  ", " ".repeat(pad));
        } else {
            let _ = write!(out, "{cell}");
        }
    }
    out.push('\n');
}

/// Named section of key-value pairs for Symfony-style `about` and `debug:*` panels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValueSection {
    /// Section heading title.
    pub title: String,
    /// Ordered `(key, value)` entries.
    pub rows: Vec<(String, String)>,
}

impl KeyValueSection {
    /// Creates a new empty section with the given heading title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    /// Appends a key-value entry to this section.
    pub fn add(&mut self, key: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.rows.push((key.into(), value.into()));
        self
    }

    /// Renders multiple sections with aligned keys across all sections.
    pub fn render_sections(sections: &[Self]) -> String {
        let max_key_width = sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0);

        let mut out = String::new();
        for (idx, section) in sections.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let _ = writeln!(out, "{}", section.title);
            let _ = writeln!(out, "{}", "-".repeat(section.title.chars().count().max(3)));
            for (key, value) in &section.rows {
                let pad = max_key_width.saturating_sub(key.chars().count());
                let _ = writeln!(out, "  {key}{}  {value}", " ".repeat(pad));
            }
        }
        out
    }

    /// Renders multiple sections with styled headings and muted key labels when
    /// `theme.is_enabled()`, or delegates to [`Self::render_sections`] when color is disabled.
    pub fn render_sections_styled(sections: &[Self], theme: Theme) -> String {
        if !theme.is_enabled() {
            return Self::render_sections(sections);
        }

        let max_key_width = sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0);

        let mut out = String::new();
        for (idx, section) in sections.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            let _ = writeln!(out, "{}", theme.heading(&section.title));
            let rule = "─".repeat(section.title.chars().count().max(3));
            let _ = writeln!(out, "{}", theme.muted(&rule));
            for (key, value) in &section.rows {
                let pad = max_key_width.saturating_sub(key.chars().count());
                let _ = writeln!(out, "  {}{}  {value}", theme.muted(key), " ".repeat(pad));
            }
        }
        out
    }
}

/// Renders categorized command groups with flush-left headings and vertically aligned descriptions
/// (plain text).
#[must_use]
pub fn render_command_groups(groups: &[(&str, &[(&str, &str)])]) -> String {
    render_command_groups_styled(groups, Theme::plain())
}

/// Renders categorized command groups with flush-left headings and vertically aligned descriptions
/// styled with `theme`.
#[must_use]
pub fn render_command_groups_styled(groups: &[(&str, &[(&str, &str)])], theme: Theme) -> String {
    let max_cmd_width = groups
        .iter()
        .flat_map(|(_, cmds)| cmds.iter())
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);

    let mut out = String::new();
    let mut first_group = true;

    for (group_name, commands) in groups {
        if commands.is_empty() {
            continue;
        }
        if !first_group {
            out.push('\n');
        }
        first_group = false;

        if theme.is_enabled() {
            let _ = writeln!(out, "{}", theme.heading(group_name));
        } else {
            let _ = writeln!(out, "{group_name}");
        }

        for (name, desc) in *commands {
            let pad = max_cmd_width.saturating_sub(name.chars().count());
            if theme.is_enabled() {
                let _ = writeln!(out, "  {}{}  {desc}", theme.command(name), " ".repeat(pad));
            } else {
                let _ = writeln!(out, "  {name}{}  {desc}", " ".repeat(pad));
            }
        }
    }

    out
}

/// Renders a Symfony Console-style grouped command list.
#[must_use]
pub fn render_grouped_list(
    title: &str,
    version: &str,
    groups: &[(&str, &[(&str, &str)])],
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{title} {version}");
    out.push('\n');
    let _ = writeln!(out, "Usage: veyrheim [OPTIONS] <command>");
    out.push('\n');
    out.push_str(&render_command_groups(groups));
    out
}

/// Renders a Symfony Console-style grouped command list with Veyrheim brand styling when
/// `theme.is_enabled()`, or delegates to [`render_grouped_list`] when color is disabled.
#[must_use]
pub fn render_grouped_list_styled(
    title: &str,
    version: &str,
    groups: &[(&str, &[(&str, &str)])],
    theme: Theme,
) -> String {
    if !theme.is_enabled() {
        return render_grouped_list(title, version, groups);
    }

    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} {} {}",
        theme.accent("◆"),
        theme.heading(title),
        theme.muted(version)
    );
    out.push('\n');
    let _ = writeln!(
        out,
        "{} veyrheim [OPTIONS] {}",
        theme.heading("Usage:"),
        theme.path("<command>")
    );
    out.push('\n');
    out.push_str(&render_command_groups_styled(groups, theme));
    out
}

/// Formats a byte count into a human-readable string (e.g. `840 B`, `512 KB`, `4.2 MB`).
#[allow(clippy::cast_precision_loss)]
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        if bytes.is_multiple_of(KB) {
            format!("{} KB", bytes / KB)
        } else {
            format!("{:.1} KB", bytes as f64 / KB as f64)
        }
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_output_formats() {
        assert_eq!(OutputFormat::parse("table").unwrap(), OutputFormat::Table);
        assert_eq!(OutputFormat::parse("TXT").unwrap(), OutputFormat::Table);
        assert_eq!(OutputFormat::parse("text").unwrap(), OutputFormat::Table);
        assert_eq!(OutputFormat::parse("json").unwrap(), OutputFormat::Json);
        assert!(OutputFormat::parse("yaml").is_err());
    }

    #[test]
    fn renders_aligned_table() {
        let mut table = Table::new(["Method", "Path", "Handler"]);
        assert!(table.is_empty());
        assert_eq!(table.len(), 0);

        table.add_row(["GET", "/api/books", "BookCollectionProvider"]);
        table.add_row(["POST", "/api/books", "CreateBookProcessor"]);

        assert!(!table.is_empty());
        assert_eq!(table.len(), 2);

        let rendered = table.render();
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "Method  Path        Handler");
        assert_eq!(lines[1], "------  ----------  ----------------------");
        assert_eq!(lines[2], "GET     /api/books  BookCollectionProvider");
        assert_eq!(lines[3], "POST    /api/books  CreateBookProcessor");
    }

    #[test]
    fn renders_key_value_sections() {
        let mut app = KeyValueSection::new("Application");
        app.add("Name", "bookstore").add("Version", "0.1.0");

        let mut env = KeyValueSection::new("Environment");
        env.add("Rust", "1.94.0");

        let rendered = KeyValueSection::render_sections(&[app, env]);
        assert!(rendered.contains("Application\n-----------\n"));
        assert!(rendered.contains("  Name     bookstore\n"));
        assert!(rendered.contains("  Version  0.1.0\n"));
        assert!(rendered.contains("Environment\n-----------\n"));
        assert!(rendered.contains("  Rust     1.94.0\n"));
    }

    #[test]
    fn renders_grouped_command_list() {
        let rendered = render_grouped_list(
            "Veyrheim CLI",
            "0.1.0",
            &[
                ("make", &[("make:resource", "Generate a new API resource")]),
                ("debug", &[("debug:router", "Display current routes")]),
            ],
        );
        assert!(
            rendered.starts_with("Veyrheim CLI 0.1.0\n\nUsage: veyrheim [OPTIONS] <command>\n\n")
        );
        assert!(rendered.contains("\nmake\n"));
        assert!(rendered.contains("  make:resource  Generate a new API resource\n"));
        assert!(rendered.contains("\n\ndebug\n"));
        assert!(rendered.contains("  debug:router   Display current routes\n"));
    }

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(840), "840 B");
        assert_eq!(format_bytes(512 * 1024), "512 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(4_404_019), "4.2 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.0 GB");
    }

    #[test]
    fn renders_styled_and_plain_tables_and_panels() {
        let mut table = Table::new(["Method", "Path"]);
        table.add_row(["GET", "/api/books"]);

        let plain = table.render_styled(Theme::plain());
        assert_eq!(plain, table.render());
        assert!(!plain.contains('\x1b'));

        let styled = table.render_styled(Theme::colored());
        assert!(styled.contains('\x1b'));
        assert!(styled.contains('╭'));
        assert!(styled.contains("GET"));
        assert!(styled.contains("/api/books"));

        let mut sec = KeyValueSection::new("Application");
        sec.add("Name", "bookstore");
        let kv_plain = KeyValueSection::render_sections_styled(&[sec.clone()], Theme::plain());
        assert_eq!(kv_plain, KeyValueSection::render_sections(&[sec.clone()]));
        let kv_styled = KeyValueSection::render_sections_styled(&[sec], Theme::colored());
        assert!(kv_styled.contains('\x1b'));
        assert!(kv_styled.contains("bookstore"));

        let list_plain = render_grouped_list_styled(
            "Veyrheim CLI",
            "0.1.0",
            &[("make", &[("make:resource", "Generate a resource")])],
            Theme::plain(),
        );
        assert!(!list_plain.contains('\x1b'));
        assert!(list_plain.contains("Usage: veyrheim [OPTIONS] <command>\n\nmake\n"));

        let list_styled = render_grouped_list_styled(
            "Veyrheim CLI",
            "0.1.0",
            &[("make", &[("make:resource", "Generate a resource")])],
            Theme::colored(),
        );
        assert!(list_styled.contains('\x1b'));
        assert!(list_styled.contains("Usage:"));
        assert!(list_styled.contains("make:resource"));
    }
}

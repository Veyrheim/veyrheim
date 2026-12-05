//! Terminal formatting utilities for tables, key-value panels, grouped command lists,
//! and human-readable byte sizes.

use std::fmt::Write as _;

use anyhow::{Result, bail};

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
}

/// Renders a Symfony Console-style grouped command list.
pub fn render_grouped_list(
    title: &str,
    version: &str,
    groups: &[(&str, &[(&str, &str)])],
) -> String {
    let max_cmd_width = groups
        .iter()
        .flat_map(|(_, cmds)| cmds.iter())
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);

    let mut out = String::new();
    let _ = writeln!(out, "{title} {version}");
    out.push('\n');
    let _ = writeln!(out, "Available commands:");

    for (group_name, commands) in groups {
        if commands.is_empty() {
            continue;
        }
        out.push('\n');
        let _ = writeln!(out, " {group_name}");
        for (name, desc) in *commands {
            let pad = max_cmd_width.saturating_sub(name.chars().count());
            let _ = writeln!(out, "  {name}{}  {desc}", " ".repeat(pad));
        }
    }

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
        assert!(rendered.starts_with("Veyrheim CLI 0.1.0\n"));
        assert!(rendered.contains(" make\n"));
        assert!(rendered.contains("  make:resource  Generate a new API resource\n"));
        assert!(rendered.contains(" debug\n"));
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
}

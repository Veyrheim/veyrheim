//! Code generation makers (`make:*`) for Veyrheim projects.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::wiring::{WireItem, WireReport, wire_into_lib_rs};

pub mod authenticator;
pub mod dto;
pub mod entity;
pub mod filter;
pub mod hook;
pub mod mapper;
pub mod processor;
pub mod provider;
pub mod seeder;
pub mod test_gen;
pub mod voter;

/// Output returned by every `make:*` command.
#[derive(Debug, Clone)]
pub struct MakerOutput {
    /// Files written to disk.
    pub written: Vec<PathBuf>,
    /// Optional `src/lib.rs` auto-wiring report.
    pub wire_report: Option<WireReport>,
    /// Human-readable summary of what was generated and next steps.
    pub summary: String,
}

/// Formats a consistent human-readable summary for a maker invocation.
pub fn format_maker_summary(output: &MakerOutput, next_steps: &[String]) -> String {
    let mut s = String::new();
    for path in &output.written {
        let _ = writeln!(s, "  created {}", path.display());
    }
    if let Some(report) = &output.wire_report {
        if report.modified {
            let _ = writeln!(
                s,
                "  wired {} ({})",
                report.file.display(),
                report.changes.join(", ")
            );
        }
        for hint in &report.manual_hints {
            let _ = writeln!(s, "  hint: {hint}");
        }
    }
    if !next_steps.is_empty() {
        s.push_str("\nNext steps:\n");
        for step in next_steps {
            let _ = writeln!(s, "  - {step}");
        }
    }
    s
}

/// Wires `item` into `<src_dir>/lib.rs` unless `no_wire` is `true` or `lib.rs` does not exist.
///
/// # Errors
///
/// Returns an error if `lib.rs` exists but cannot be read or written.
#[allow(clippy::needless_pass_by_value)]
pub fn maybe_wire(src_dir: &Path, item: WireItem, no_wire: bool) -> Result<Option<WireReport>> {
    if no_wire {
        return Ok(None);
    }
    let lib_rs = src_dir.join("lib.rs");
    if !lib_rs.exists() {
        return Ok(None);
    }
    wire_into_lib_rs(&lib_rs, &item).map(Some)
}

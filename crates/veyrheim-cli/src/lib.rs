//! Library backing the `veyrheim` CLI.
//!
//! Planned commands (Phase 6):
//!
//! - `veyrheim new` — scaffold a new Veyrheim project.
//! - `veyrheim make:resource` — generate a resource contract plus explicit provider/processor
//!   skeletons for selected operations (optionally with `veyrheim-seaorm` helpers).
//! - `veyrheim generate:ts` — generate TypeScript types and client helpers from OpenAPI 3.1.

/// CLI package version string.
///
/// # Examples
///
/// ```
/// assert!(!veyrheim_cli::VERSION.is_empty());
/// ```
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
